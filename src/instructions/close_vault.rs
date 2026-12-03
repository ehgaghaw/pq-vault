use arrayref::array_refs;
use pinocchio::{account_info::AccountInfo, program_error::ProgramError, ProgramResult};
use solana_winternitz::{Signature, VerifyingKey, PUBLIC_KEY_LEN, SIGNATURE_LEN};

pub struct CloseVault {
    signature: Signature,
    pubkey: VerifyingKey,
    bump: [u8; 1],
}

impl CloseVault {
    pub fn deserialize(bytes: &[u8]) -> Result<Self, ProgramError> {
        let data: [u8; SIGNATURE_LEN + PUBLIC_KEY_LEN + 1] = bytes
            .try_into()
            .map_err(|_| ProgramError::InvalidInstructionData)?;

        let (signature_bytes, pubkey_bytes, bump) =
            array_refs![&data, SIGNATURE_LEN, PUBLIC_KEY_LEN, 1];

        Ok(Self {
            signature: Signature::from_bytes(signature_bytes),
            pubkey: VerifyingKey::from_bytes(pubkey_bytes),
            bump: *bump,
        })
    }

    pub fn process(&self, accounts: &[AccountInfo]) -> ProgramResult {
        // Assert we have exactly 2 accounts
        let [vault, refund] = accounts else {
            return Err(ProgramError::NotEnoughAccountKeys);
        };

        // Verify the signature over the digest of our Close message
        let digest = solana_nostd_sha256::hashv(&[refund.key().as_ref()]);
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

        // Close Vault and refund balance to Refund account
        *refund.try_borrow_mut_lamports()? += vault.lamports();
        vault.close()
    }
}
