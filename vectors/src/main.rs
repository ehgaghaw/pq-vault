//! Prints JSON test vectors made with the Rust `solana-winternitz` library:
//! keys from fixed bytes, the vault address, and the exact split and close
//! instruction data the vault program accepts.
use sha2::{Digest, Sha256};
use solana_address::Address;
use solana_winternitz::{
    hazmat::{OneTime, SecretKey},
    SigningError,
};

// GbjewrHaNAd4zZ7KZjHDAANaFXU9CXXaJtRcGWxBz3n, as declared in ../src/lib.rs
const PROGRAM_ID: [u8; 32] = [
    0x03, 0xfe, 0xfc, 0xd3, 0x3e, 0x3a, 0x8e, 0x97, 0x5d, 0x1f, 0x23, 0x4e, 0xba, 0x36, 0x1c, 0xd2,
    0x0f, 0x11, 0x09, 0xa6, 0xf9, 0x62, 0xce, 0x09, 0x06, 0x94, 0xdd, 0xb3, 0x8a, 0x80, 0x54, 0x05,
];

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// A fixed byte stream: block n is SHA-256("pq-vault-vectors" ‖ label ‖ seed ‖ n).
/// Every fill call starts on a new block.
fn stream(label: &'static str, seed: u32) -> impl FnMut(&mut [u8]) -> Result<(), SigningError> {
    let mut counter: u32 = 0;
    move |out: &mut [u8]| {
        for chunk in out.chunks_mut(32) {
            let block = sha256(&[
                b"pq-vault-vectors",
                label.as_bytes(),
                &seed.to_le_bytes(),
                &counter.to_le_bytes(),
            ]);
            counter += 1;
            chunk.copy_from_slice(&block[..chunk.len()]);
        }
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

struct Key {
    secrets: [u8; 828],
    parameter: [u8; 18],
    key: SecretKey,
    pubkey: [u8; 41],
    hash: [u8; 32],
    vault: Address,
    bump: u8,
}

fn key(seed: u32) -> Key {
    let mut fill = stream("key", seed);
    let mut secrets = [0u8; 828];
    fill(&mut secrets).unwrap();
    let mut parameter = [0u8; 18];
    fill(&mut parameter).unwrap();
    let key = SecretKey::from_secrets(&secrets, parameter).unwrap();
    let pubkey = key.verifying_key().to_bytes();
    let hash = sha256(&[&pubkey]);
    let (vault, bump) = Address::find_program_address(&[&hash], &Address::new_from_array(PROGRAM_ID));
    Key {
        secrets,
        parameter,
        key,
        pubkey,
        hash,
        vault,
        bump,
    }
}

fn common(k: &Key, seed: u32) -> String {
    format!(
        "\"seed\":{seed},\"secrets\":\"{}\",\"parameter\":\"{}\",\"public_key\":\"{}\",\"public_key_hash\":\"{}\",\"vault\":\"{}\",\"bump\":{},\"open_data\":\"{}\"",
        hex(&k.secrets),
        hex(&k.parameter),
        hex(&k.pubkey),
        hex(&k.hash),
        k.vault,
        k.bump,
        hex(&[&[0u8][..], &k.hash, &[k.bump]].concat()),
    )
}

fn main() {
    let mut out = Vec::new();
    for i in 0..12u32 {
        // Split: amount ‖ split ‖ refund, signed over its SHA-256
        let k = key(2 * i);
        let amount: u64 = 1_000_000 * (i as u64 + 1) + i as u64;
        let split = sha256(&[b"split", &i.to_le_bytes()]);
        let refund = sha256(&[b"refund", &i.to_le_bytes()]);
        let mut message = [0u8; 72];
        message[0..8].copy_from_slice(&amount.to_le_bytes());
        message[8..40].copy_from_slice(&split);
        message[40..].copy_from_slice(&refund);
        let digest = sha256(&[&message]);
        let signature = k.key.sign_at(0, &digest, stream("salt", 2 * i)).unwrap().to_bytes();
        k.key
            .verifying_key()
            .verify(&digest, &solana_winternitz::Signature::from_bytes(&signature))
            .unwrap();
        let data = [&[1u8][..], &signature, &k.pubkey, &amount.to_le_bytes(), &[k.bump]].concat();
        out.push(format!(
            "{{\"kind\":\"split\",{},\"amount\":\"{amount}\",\"split\":\"{}\",\"refund\":\"{}\",\"digest\":\"{}\",\"signature\":\"{}\",\"data\":\"{}\"}}",
            common(&k, 2 * i),
            hex(&split),
            hex(&refund),
            hex(&digest),
            hex(&signature),
            hex(&data),
        ));

        // Close: signed over the SHA-256 of the refund address
        let k = key(2 * i + 1);
        let to = sha256(&[b"to", &i.to_le_bytes()]);
        let digest = sha256(&[&to]);
        let signature = k.key.sign_at(0, &digest, stream("salt", 2 * i + 1)).unwrap().to_bytes();
        k.key
            .verifying_key()
            .verify(&digest, &solana_winternitz::Signature::from_bytes(&signature))
            .unwrap();
        let data = [&[2u8][..], &signature, &k.pubkey, &[k.bump]].concat();
        out.push(format!(
            "{{\"kind\":\"close\",{},\"refund\":\"{}\",\"digest\":\"{}\",\"signature\":\"{}\",\"data\":\"{}\"}}",
            common(&k, 2 * i + 1),
            hex(&to),
            hex(&digest),
            hex(&signature),
            hex(&data),
        ));
    }
    println!(
        "{{\"library\":\"solana-winternitz 0.3.0\",\"program_id\":\"{}\",\"vectors\":[\n{}\n]}}",
        Address::new_from_array(PROGRAM_ID),
        out.join(",\n")
    );
}
