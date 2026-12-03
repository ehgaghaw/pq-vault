pub mod instructions;
use instructions::*;

#[cfg(test)]
pub mod tests;

use pinocchio::{
    account_info::AccountInfo, entrypoint, program_error::ProgramError, pubkey::Pubkey,
    ProgramResult,
};

// GbjewrHaNAd4zZ7KZjHDAANaFXU9CXXaJtRcGWxBz3n
pub const ID: Pubkey = [
    0x03, 0xfe, 0xfc, 0xd3, 0x3e, 0x3a, 0x8e, 0x97, 0x5d, 0x1f, 0x23, 0x4e, 0xba, 0x36, 0x1c, 0xd2,
    0x0f, 0x11, 0x09, 0xa6, 0xf9, 0x62, 0xce, 0x09, 0x06, 0x94, 0xdd, 0xb3, 0x8a, 0x80, 0x54, 0x05,
];

entrypoint!(process_instruction);

fn process_instruction(
    _program_id: &Pubkey,
    accounts: &[AccountInfo],
    instruction_data: &[u8],
) -> ProgramResult {
    let (discriminator, data) = instruction_data
        .split_first()
        .ok_or(ProgramError::InvalidInstructionData)?;
    match VaultInstructions::try_from(discriminator)? {
        VaultInstructions::SplitVault => SplitVault::deserialize(data)?.process(accounts),
        VaultInstructions::OpenVault => OpenVault::deserialize(data)?.process(accounts),
        VaultInstructions::CloseVault => CloseVault::deserialize(data)?.process(accounts),
    }
}
