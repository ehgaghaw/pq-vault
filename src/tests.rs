#[cfg(test)]
mod tests {
    use mollusk_svm::{
        program::keyed_account_for_system_program, result::InstructionResult, Mollusk,
    };
    use solana_account::Account;
    use solana_address::Address;
    use solana_instruction::{AccountMeta, Instruction};
    use solana_winternitz::{hazmat::SecretKey, SigningError};

    use crate::VaultInstructions;

    const PROGRAM: &str = "target/deploy/solana_winternitz_vault";
    const VAULT_LAMPORTS: u64 = 100_000_000;
    // Above the rent-exempt minimum, which a new account must receive to exist.
    const SPLIT_LAMPORTS: u64 = 1_337_000;

    // Test-only byte source so each test gets its own keys and salts. Not for real keys.
    fn rng(seed: u64) -> impl FnMut(&mut [u8]) -> Result<(), SigningError> {
        let mut state = seed.wrapping_mul(0x9e3779b97f4a7c15) | 1;
        move |bytes: &mut [u8]| {
            for byte in bytes.iter_mut() {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *byte = (state >> 24) as u8;
            }
            Ok(())
        }
    }

    fn program_id() -> Address {
        Address::new_from_array(crate::ID)
    }

    fn system_account(lamports: u64) -> Account {
        Account::new(lamports, 0, &Address::default())
    }

    struct Vault {
        key: SecretKey,
        pubkey: [u8; 41],
        hash: [u8; 32],
        address: Address,
        bump: u8,
        seed: u64,
    }

    impl Vault {
        fn new(seed: u64) -> Self {
            let key = SecretKey::generate(rng(seed)).unwrap();
            let pubkey = key.verifying_key().to_bytes();
            let hash = solana_nostd_sha256::hashv(&[pubkey.as_ref()]);
            let (address, bump) = Address::find_program_address(&[&hash], &program_id());
            Self {
                key,
                pubkey,
                hash,
                address,
                bump,
                seed,
            }
        }

        fn account(&self) -> Account {
            Account::new(VAULT_LAMPORTS, 0, &program_id())
        }

        fn sign(&self, message: &[u8]) -> [u8; 849] {
            let digest = solana_nostd_sha256::hashv(&[message]);
            self.key
                .sign_at(0, &digest, rng(self.seed ^ 0xa5a5))
                .unwrap()
                .to_bytes()
        }

        fn sign_split(&self, amount: u64, split: &Address, refund: &Address) -> [u8; 849] {
            let mut message = [0u8; 72];
            message[0..8].clone_from_slice(&amount.to_le_bytes());
            message[8..40].clone_from_slice(split.as_ref());
            message[40..].clone_from_slice(refund.as_ref());
            self.sign(&message)
        }

        fn sign_close(&self, refund: &Address) -> [u8; 849] {
            self.sign(refund.as_ref())
        }

        fn split(
            &self,
            signature: &[u8; 849],
            amount: u64,
            split: &Address,
            refund: &Address,
        ) -> Instruction {
            Instruction::new_with_bytes(
                program_id(),
                &[
                    [VaultInstructions::SplitVault as u8].as_ref(),
                    signature.as_ref(),
                    self.pubkey.as_ref(),
                    amount.to_le_bytes().as_ref(),
                    [self.bump].as_ref(),
                ]
                .concat(),
                vec![
                    AccountMeta::new(self.address, false),
                    AccountMeta::new(*split, false),
                    AccountMeta::new(*refund, false),
                ],
            )
        }

        fn close(&self, signature: &[u8; 849], refund: &Address) -> Instruction {
            Instruction::new_with_bytes(
                program_id(),
                &[
                    [VaultInstructions::CloseVault as u8].as_ref(),
                    signature.as_ref(),
                    self.pubkey.as_ref(),
                    [self.bump].as_ref(),
                ]
                .concat(),
                vec![
                    AccountMeta::new(self.address, false),
                    AccountMeta::new(*refund, false),
                ],
            )
        }
    }

    fn lamports(result: &InstructionResult, address: &Address) -> u64 {
        result
            .resulting_accounts
            .iter()
            .find(|(a, _)| a == address)
            .unwrap()
            .1
            .lamports
    }

    // A closed vault is left with zero lamports, and the network deletes accounts
    // with zero lamports when the transaction ends. Model that between instructions.
    fn purge_closed(accounts: &[(Address, Account)], vault: &Address) -> Vec<(Address, Account)> {
        accounts
            .iter()
            .map(|(address, account)| {
                if address == vault {
                    assert_eq!(account.lamports, 0);
                    assert!(account.data.is_empty());
                    (*address, Account::default())
                } else {
                    (*address, account.clone())
                }
            })
            .collect()
    }

    fn refused(result: &InstructionResult, accounts: &[(Address, Account)]) {
        assert!(result.raw_result.is_err(), "the instruction was accepted");
        assert_eq!(result.resulting_accounts, accounts, "accounts changed");
    }

    // Size of a legacy transaction with one fee payer signature, a compute unit
    // limit, a compute unit price and `instruction`.
    fn transaction_size(instruction: &Instruction) -> usize {
        fn compact(n: usize) -> usize {
            if n < 0x80 {
                1
            } else {
                2
            }
        }
        // fee payer, the instruction's accounts, the vault program, the compute budget program
        let keys = 1 + instruction.accounts.len() + 2;
        let compute_unit_limit = 1 + 1 + 1 + 5;
        let compute_unit_price = 1 + 1 + 1 + 9;
        let vault = 1
            + compact(instruction.accounts.len())
            + instruction.accounts.len()
            + compact(instruction.data.len())
            + instruction.data.len();
        (1 + 64)
            + 3
            + (compact(keys) + 32 * keys)
            + 32
            + 1
            + compute_unit_limit
            + compute_unit_price
            + vault
    }

    #[test]
    fn open_vault() {
        let vault = Vault::new(1);
        let payer = Address::new_from_array([2; 32]);
        let (system_program, system_program_data) = keyed_account_for_system_program();

        let open_vault_instruction = Instruction::new_with_bytes(
            program_id(),
            &[
                [VaultInstructions::OpenVault as u8].as_ref(),
                vault.hash.as_ref(),
                [vault.bump].as_ref(),
            ]
            .concat(),
            vec![
                AccountMeta::new(payer, true),
                AccountMeta::new(vault.address, false),
                AccountMeta::new_readonly(system_program, false),
            ],
        );

        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (payer, system_account(100_000_000)),
            (vault.address, Account::default()),
            (system_program, system_program_data),
        ];
        let result = mollusk.process_instruction(&open_vault_instruction, &accounts);

        assert!(result.raw_result.is_ok(), "{:?}", result.raw_result);
        let opened = &result
            .resulting_accounts
            .iter()
            .find(|(a, _)| a == &vault.address)
            .unwrap()
            .1;
        assert_eq!(opened.owner, program_id());
        assert!(opened.lamports > 0);
        assert_eq!(opened.lamports + lamports(&result, &payer), 100_000_000);
        assert!(opened.data.is_empty());
        eprintln!("open: {} CU", result.compute_units_consumed);

        // The wrong bump or the wrong hash cannot open this vault
        for offset in [1, 33] {
            let mut bad = open_vault_instruction.clone();
            bad.data[offset] ^= 1;
            refused(&mollusk.process_instruction(&bad, &accounts), &accounts);
        }
    }

    #[test]
    fn split_vault() {
        let vault = Vault::new(2);
        let split = Vault::new(3).address;
        let refund = Vault::new(4).address;

        let signature = vault.sign_split(SPLIT_LAMPORTS, &split, &refund);
        let split_vault_instruction = vault.split(&signature, SPLIT_LAMPORTS, &split, &refund);

        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (split, Account::new(0, 0, &program_id())),
            (refund, Account::new(0, 0, &program_id())),
        ];
        let result = mollusk.process_instruction(&split_vault_instruction, &accounts);

        assert!(result.raw_result.is_ok(), "{:?}", result.raw_result);
        assert_eq!(lamports(&result, &vault.address), 0);
        assert_eq!(lamports(&result, &split), SPLIT_LAMPORTS);
        assert_eq!(lamports(&result, &refund), VAULT_LAMPORTS - SPLIT_LAMPORTS);
        eprintln!("split: {} CU", result.compute_units_consumed);

        // Ensure our transaction isn't oversized
        let len = transaction_size(&split_vault_instruction);
        eprintln!("split: {} bytes", len);
        assert!(len <= 1232)
    }

    #[test]
    fn close_vault() {
        let vault = Vault::new(5);
        let to = Address::new_from_array([6; 32]);

        let signature = vault.sign_close(&to);
        let close_vault_instruction = vault.close(&signature, &to);

        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (to, system_account(900_000_000)),
        ];
        let result = mollusk.process_instruction(&close_vault_instruction, &accounts);

        assert!(result.raw_result.is_ok(), "{:?}", result.raw_result);
        assert_eq!(lamports(&result, &vault.address), 0);
        assert_eq!(lamports(&result, &to), 900_000_000 + VAULT_LAMPORTS);
        eprintln!("close: {} CU", result.compute_units_consumed);

        // Ensure our transaction isn't oversized
        let len = transaction_size(&close_vault_instruction);
        eprintln!("close: {} bytes", len);
        assert!(len <= 1232)
    }

    #[test]
    fn wrong_signature_refused() {
        let vault = Vault::new(7);
        let other = Vault::new(8);
        let split = Address::new_from_array([9; 32]);
        let refund = Address::new_from_array([10; 32]);
        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (split, system_account(0)),
            (refund, system_account(0)),
        ];

        let signature = vault.sign_split(SPLIT_LAMPORTS, &split, &refund);
        let good = vault.split(&signature, SPLIT_LAMPORTS, &split, &refund);

        // One flipped bit in the salt, in the first and last chain element, in the
        // public key (leaf and parameter) and in the bump.
        for offset in [1, 1 + 21, 849, 850, 850 + 40, good.data.len() - 1] {
            let mut bad = good.clone();
            bad.data[offset] ^= 1;
            refused(&mollusk.process_instruction(&bad, &accounts), &accounts);
        }

        // Too short and too long
        let mut short = good.clone();
        short.data.pop();
        refused(&mollusk.process_instruction(&short, &accounts), &accounts);
        let mut long = good.clone();
        long.data.push(0);
        refused(&mollusk.process_instruction(&long, &accounts), &accounts);

        // A valid signature from another key, with that key's own public key and bump
        let forged = other.sign_split(SPLIT_LAMPORTS, &split, &refund);
        let mut bad = other.split(&forged, SPLIT_LAMPORTS, &split, &refund);
        bad.accounts[0] = AccountMeta::new(vault.address, false);
        refused(&mollusk.process_instruction(&bad, &accounts), &accounts);

        // A valid signature from another key presented with this vault's public key
        let bad = vault.split(&forged, SPLIT_LAMPORTS, &split, &refund);
        refused(&mollusk.process_instruction(&bad, &accounts), &accounts);

        // The same for close
        let close_accounts = vec![
            (vault.address, vault.account()),
            (refund, system_account(0)),
        ];
        let signature = vault.sign_close(&refund);
        let good_close = vault.close(&signature, &refund);
        for offset in [1, 1 + 21, 849, 850, 850 + 40, good_close.data.len() - 1] {
            let mut bad = good_close.clone();
            bad.data[offset] ^= 1;
            refused(
                &mollusk.process_instruction(&bad, &close_accounts),
                &close_accounts,
            );
        }
        let forged = other.sign_close(&refund);
        let bad = vault.close(&forged, &refund);
        refused(
            &mollusk.process_instruction(&bad, &close_accounts),
            &close_accounts,
        );

        // The untouched instructions are still accepted
        assert!(mollusk
            .process_instruction(&good, &accounts)
            .raw_result
            .is_ok());
        assert!(mollusk
            .process_instruction(&good_close, &close_accounts)
            .raw_result
            .is_ok());
    }

    #[test]
    fn different_amount_or_recipient_refused() {
        let vault = Vault::new(11);
        let split = Address::new_from_array([12; 32]);
        let refund = Address::new_from_array([13; 32]);
        let thief = Address::new_from_array([14; 32]);
        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (split, system_account(0)),
            (refund, system_account(0)),
            (thief, system_account(0)),
        ];
        let run = |instruction: &Instruction| {
            let used: Vec<(Address, Account)> = accounts
                .iter()
                .filter(|(a, _)| instruction.accounts.iter().any(|m| &m.pubkey == a))
                .cloned()
                .collect();
            let ordered: Vec<(Address, Account)> = instruction
                .accounts
                .iter()
                .map(|m| used.iter().find(|(a, _)| a == &m.pubkey).unwrap().clone())
                .collect();
            refused(&mollusk.process_instruction(instruction, &ordered), &ordered);
        };

        let signature = vault.sign_split(SPLIT_LAMPORTS, &split, &refund);

        // A different amount
        for amount in [0, SPLIT_LAMPORTS - 1, SPLIT_LAMPORTS + 1, VAULT_LAMPORTS] {
            run(&vault.split(&signature, amount, &split, &refund));
        }
        // A different split account, a different refund account, the two swapped
        for (s, r) in [(&thief, &refund), (&split, &thief), (&refund, &split)] {
            run(&vault.split(&signature, SPLIT_LAMPORTS, s, r));
        }

        // A close signature cannot pay a different account
        let close_signature = vault.sign_close(&refund);
        run(&vault.close(&close_signature, &thief));

        // A split signature cannot be used to close, and a close signature cannot be used to split
        for to in [&split, &refund, &thief] {
            run(&vault.close(&signature, to));
        }
        run(&vault.split(&close_signature, SPLIT_LAMPORTS, &split, &refund));
        run(&vault.split(&close_signature, 0, &thief, &refund));
    }

    #[test]
    fn split_larger_than_balance_refused() {
        let vault = Vault::new(15);
        let split = Address::new_from_array([16; 32]);
        let refund = Address::new_from_array([17; 32]);
        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (split, system_account(0)),
            (refund, system_account(0)),
        ];

        for amount in [VAULT_LAMPORTS + 1, 2 * VAULT_LAMPORTS, u64::MAX] {
            // Correctly signed by the owner, but more than the vault holds
            let signature = vault.sign_split(amount, &split, &refund);
            let bad = vault.split(&signature, amount, &split, &refund);
            refused(&mollusk.process_instruction(&bad, &accounts), &accounts);
        }

        // Exactly the balance is allowed: everything goes to the split account
        let signature = vault.sign_split(VAULT_LAMPORTS, &split, &refund);
        let all = vault.split(&signature, VAULT_LAMPORTS, &split, &refund);
        let result = mollusk.process_instruction(&all, &accounts);
        assert!(result.raw_result.is_ok(), "{:?}", result.raw_result);
        assert_eq!(lamports(&result, &split), VAULT_LAMPORTS);
        assert_eq!(lamports(&result, &refund), 0);
    }

    #[test]
    fn replay_moves_nothing() {
        let vault = Vault::new(18);
        let split = Address::new_from_array([19; 32]);
        let refund = Address::new_from_array([20; 32]);
        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (split, system_account(0)),
            (refund, system_account(0)),
        ];

        let signature = vault.sign_split(SPLIT_LAMPORTS, &split, &refund);
        let instruction = vault.split(&signature, SPLIT_LAMPORTS, &split, &refund);
        let first = mollusk.process_instruction(&instruction, &accounts);
        assert!(first.raw_result.is_ok(), "{:?}", first.raw_result);

        // The vault is closed: it holds nothing, so the network deletes it
        let after = purge_closed(&first.resulting_accounts, &vault.address);

        // Sending the same instruction again is refused and moves nothing
        let replay = mollusk.process_instruction(&instruction, &after);
        eprintln!("replay of a spent split: {:?}", replay.raw_result);
        refused(&replay, &after);

        // The same for close
        let vault = Vault::new(21);
        let accounts = vec![
            (vault.address, vault.account()),
            (refund, system_account(0)),
        ];
        let signature = vault.sign_close(&refund);
        let instruction = vault.close(&signature, &refund);
        let first = mollusk.process_instruction(&instruction, &accounts);
        assert!(first.raw_result.is_ok(), "{:?}", first.raw_result);
        let after = purge_closed(&first.resulting_accounts, &vault.address);
        let replay = mollusk.process_instruction(&instruction, &after);
        eprintln!("replay of a spent close: {:?}", replay.raw_result);
        assert_eq!(replay.resulting_accounts, after);
    }

    #[test]
    fn closed_vault_cannot_be_spent_again() {
        let vault = Vault::new(22);
        let refund = Address::new_from_array([23; 32]);
        let thief = Address::new_from_array([24; 32]);
        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (refund, system_account(0)),
        ];

        let signature = vault.sign_close(&refund);
        let first = mollusk.process_instruction(&vault.close(&signature, &refund), &accounts);
        assert!(first.raw_result.is_ok(), "{:?}", first.raw_result);
        let closed = purge_closed(&first.resulting_accounts, &vault.address)[0].clone();

        // The spent signature cannot be pointed at anyone else
        let after = vec![closed.clone(), (thief, system_account(0))];
        let bad = vault.close(&signature, &thief);
        refused(&mollusk.process_instruction(&bad, &after), &after);

        // Money sent to the closed address without opening it again cannot be taken
        // with the spent signature: the vault no longer belongs to the program.
        let mut funded = vec![closed, (refund, system_account(0))];
        funded[0].1.lamports = 5_000_000;
        let replay = mollusk.process_instruction(&vault.close(&signature, &refund), &funded);
        refused(&replay, &funded);
    }

    // The program keeps no record of spent keys: closing a vault erases it. If the
    // same vault is opened again and funded, the old signature is still valid, but
    // only for exactly what the owner signed. Clients must never reopen a spent vault.
    #[test]
    fn reopened_vault_only_pays_what_was_signed() {
        let vault = Vault::new(25);
        let refund = Address::new_from_array([26; 32]);
        let thief = Address::new_from_array([27; 32]);
        let mollusk = Mollusk::new(&program_id(), PROGRAM);
        let accounts = vec![
            (vault.address, vault.account()),
            (refund, system_account(0)),
        ];

        let signature = vault.sign_close(&refund);
        let first = mollusk.process_instruction(&vault.close(&signature, &refund), &accounts);
        assert!(first.raw_result.is_ok(), "{:?}", first.raw_result);

        // Reopened (owned by the program again) and funded.
        // Nobody else can be paid from it with the old signature.
        let reopened = vec![(vault.address, vault.account()), (thief, system_account(0))];
        let bad = vault.close(&signature, &thief);
        refused(&mollusk.process_instruction(&bad, &reopened), &reopened);

        // The old signature still pays the account the owner signed for
        let reopened = vec![
            (vault.address, vault.account()),
            (refund, system_account(VAULT_LAMPORTS)),
        ];
        let replay = mollusk.process_instruction(&vault.close(&signature, &refund), &reopened);
        assert!(replay.raw_result.is_ok(), "{:?}", replay.raw_result);
        assert_eq!(lamports(&replay, &refund), 2 * VAULT_LAMPORTS);
    }

    #[test]
    fn unopened_vault_refused() {
        let vault = Vault::new(28);
        let refund = Address::new_from_array([29; 32]);
        let mollusk = Mollusk::new(&program_id(), PROGRAM);

        // Lamports at the vault address that the program does not own
        let accounts = vec![
            (vault.address, system_account(VAULT_LAMPORTS)),
            (refund, system_account(0)),
        ];
        let signature = vault.sign_close(&refund);
        let result = mollusk.process_instruction(&vault.close(&signature, &refund), &accounts);
        refused(&result, &accounts);
    }
}
