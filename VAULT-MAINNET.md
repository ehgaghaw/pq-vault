# Taking the vault to mainnet

Nothing in this file has been done. The program is on **devnet only**. This is the checklist for the day you decide to go to mainnet. Every step that spends real SOL is marked.

**Read this first.** This program is an unaudited community port of Dean Little's Winternitz Vault to his current libraries (see "About this fork" in the Readme). It verifies hash-based signatures and holds SOL. A bug here loses money for good. Do not deploy to mainnet before somebody qualified has reviewed the diff, ideally Dean Little himself.

## 0. Before anything

1. Get the diff reviewed: https://github.com/ehgaghaw/pq-vault/compare/beb312c7a62914079d68e7eee2c1a3e44bda7a3d...master
2. Check that mainnet accepts this program format. The build is SBPF v3. Devnet and testnet only accept v3 (SIMD-0500). Mainnet has to have v3 deployment switched on, otherwise the deploy fails with `sbpf_version ... not enabled` and costs only the upload fees. Check with `solana feature status -u mainnet-beta | grep -i sbpf`, or just read the result of the deploy job: a refused deploy returns the upload rent.
3. Decide who holds the upgrade key until it is revoked (step 3). Until then, that key can replace the program and take every vault.

## 1. Cost (real SOL)

Measured on 2026-12-03 with `getMinimumBalanceForRentExemption` on mainnet. Check again on the day; rent can change.

| What | Size | SOL |
|---|---|---|
| Program data account (the 18,872-byte program + 45-byte header) | 18,917 bytes | 0.0967486 |
| Program account | 36 bytes | 0.0008331 |
| Upload and deploy fees (about 20 transactions) | | about 0.0002 |
| **Total** | | **about 0.098 SOL** |

Put **0.15 SOL** in the deployer so a retry has room. The rent stays locked for as long as the program exists. After the upgrade authority is revoked it can never be taken back.

Each user's vault costs them the minimum balance of an empty account (0.0006502 SOL on mainnet that day), which comes back to them when the vault is closed.

## 2. Deploy (real SOL)

The deploy runs in GitHub Actions, the same way as devnet. Nothing is installed on a PC.

1. Use a **new deployer key** for mainnet, created in a place only you control, and store it as a new repository secret (for example `MAINNET_DEPLOYER_KEYPAIR`). Do not reuse the devnet deployer.
2. Keep the **same program key** (`PROGRAM_KEYPAIR`). The program ID `GbjewrHaNAd4zZ7KZjHDAANaFXU9CXXaJtRcGWxBz3n` is compiled into the program (vault addresses are derived from it), so the same key gives the same ID and the exact same file on both networks.
3. In `.github/workflows/build.yml`, copy the "Deploy to devnet" step to a "Deploy to mainnet" step: replace `devnet` with `mainnet-beta`, use the new deployer secret, and gate it on `inputs.deploy == 'mainnet'`. Keep every other line, in particular the lines that keep keys and recovery phrases out of the log.
4. Send 0.15 SOL to the new deployer's address.
5. Start the workflow by hand with `deploy = mainnet`.
6. The job prints the program ID and the deploy signature. If it fails, it closes the upload account and the rent returns to the deployer.

## 3. Verify the build, then revoke the upgrade authority

Do these in this order. Revoking is permanent.

1. **Verify.** The build is reproducible: every CI run so far produced the same file, sha256 `ab3249de370554b6c86cd2888942a575a37ecd140cdf017ff647efb67c39e23b`, 18,872 bytes. Download the `program` artifact of the deploy run and compare it with the chain:
   ```
   CHECK_RPC=https://api.mainnet-beta.solana.com node scripts/vault-check.mjs path/to/solana_winternitz_vault.so
   ```
   (the script is in the PQS site repository). It must print `MATCH`. Anyone can repeat this: check out the commit, run the workflow in their own fork, and compare the hash. For a public badge, `solana-verify verify-from-repo` against this repository at the deployed commit does the same thing through OtterSec's verifier.
2. **Test with small amounts.** Open a vault with 0.001 SOL, split, close. Check each transaction.
3. **Revoke** (in a workflow step, with the mainnet deployer secret):
   ```
   solana program set-upgrade-authority GbjewrHaNAd4zZ7KZjHDAANaFXU9CXXaJtRcGWxBz3n --final -u mainnet-beta --keypair deployer.json
   ```
   Then `solana program show <ID> -u mainnet-beta` must say `Authority: none`. From then on nobody, including you, can change or close the program. A bug found later cannot be fixed; users would have to move to a new program.
4. Delete the mainnet deployer secret from GitHub.

## 4. What changes in the site

Only configuration: `NEXT_PUBLIC_CLUSTER=mainnet`, mainnet RPC URLs, and `NEXT_PUBLIC_VAULT_PROGRAM` if the ID is different. Keep `NEXT_PUBLIC_VAULT_CAP_SOL` low at first. The vault's label ("Unaudited. Community port...") stays until there is an audit.

## 5. Properties of the program users must live with

These are the original design, not bugs of the port, and the site's client is built around them.

- **One key, one signature.** A vault's key may sign exactly once. Two different signatures from one key let an attacker forge more. The program cannot stop a client from doing this; the client must.
- **The program keeps no record of spent keys.** If a closed vault's address is opened and funded again, the old signature is valid again for the recipients it named. Never reopen a spent vault.
- **SOL sent to a vault address that is not open is stuck.** `open` creates the account and fails if it already holds SOL, and only the program can move SOL out of the address. Never show a vault address as a place to send SOL.
- **A split pays the remainder to whatever account is named.** If that account is not an open vault whose key you hold, the remainder is gone.
