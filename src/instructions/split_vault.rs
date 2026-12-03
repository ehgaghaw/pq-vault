use arrayref::array_refs;
use pinocchio::{account_info::AccountInfo, program_error::ProgramError, ProgramResult};
use solana_winternitz::{Signature, VerifyingKey, PUBLIC_KEY_LEN, SIGNATURE_LEN};

pub struct SplitVault {
    signature: Signature,
    pubkey: VerifyingKey,
    amount: u64,
    bump: [u8; 1],
}

impl SplitVault {
    pub fn deserialize(bytes: &[u8]) -> Result<Self, ProgramError> {
        let data: [u8; SIGNATURE_LEN + PUBLIC_KEY_LEN + 9] = bytes
            .try_into()
            .map_err(|_| ProgramError::InvalidInstructionData)?;

        let (signature_bytes, pubkey_bytes, amount_bytes, bump) =
            array_refs![&data, SIGNATURE_LEN, PUBLIC_KEY_LEN, 8, 1];

        Ok(Self {
            signature: Signature::from_bytes(signature_bytes),
            pubkey: VerifyingKey::from_bytes(pubkey_bytes),
            amount: u64::from_le_bytes(*amount_bytes),
            bump: *bump,
        })
    }

    pub fn process(&self, accounts: &[AccountInfo]) -> ProgramResult {
        // Assert we have exactly 2 accounts
        let [vault, split, refund] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        // Assemble our Split message
        let mut message = [0u8; 72];
        message[0..8].clone_from_slice(&self.amount.to_le_bytes());
        message[8..40].clone_from_slice(split.key());
        message[40..].clone_from_slice(refund.key());

        // Verify the signature over the digest of our Split message
        let digest = solana_nostd_sha256::hashv(&[message.as_ref()]);
        self.pubkey
            .verify(&digest, &self.signature)
            .map_err(|_| ProgramError::MissingRequiredSignature)?;

        // Hash our pubkey
        let hash = solana_nostd_sha256::hashv(&[self.pubkey.as_bytes().as_ref()]);

        // Fast PDA equivalence check
        if solana_nostd_sha256::hashv(&[
            hash.as_ref(),
            self.bump.as_ref(),
            crate::ID.as_ref(),
            b"ProgramDerivedAddress",
        ])
        .ne(vault.key())
        {
            return Err(ProgramError::MissingRequiredSignature);
        }

        // Close Vault, send split balance to Split account, refund remainder to Refund account
        *split.try_borrow_mut_lamports()? += self.amount;
        *refund.try_borrow_mut_lamports()? += vault.lamports().saturating_sub(self.amount);

        vault.close()
    }
}
