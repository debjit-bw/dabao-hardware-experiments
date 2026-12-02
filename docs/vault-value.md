# Vault deposits: checking what your shares are really worth

Most checks work from events: "1 share minted", "0.0001 ETH sent". For honest tokens, events
are exact. But some losses don't show up in events at all. When you deposit into a vault, the
event says how many shares you got, not what they're worth.

This rule doesn't use events. After simulating a deposit, the board asks the vault, on the
state **after** the transaction, what the new shares would redeem for. If they're worth less
than you paid (beyond the policy's slippage allowance), it refuses.

Code: `crates/verified-sim/src/vaults.rs` (the reads), `crates/policy/src/lib.rs` (the rule),
`contracts/src/DemoVault.sol` (the demo vault), `demo/vault/` (the attack).

## The attack: share inflation

A vault prices its shares as `assets held / shares issued`. Anyone can raise that price by
sending assets straight to the vault. On a new or nearly empty vault:

1. the attacker deposits 1 wei and gets 1 share;
2. the attacker sends 0.00006 ETH straight to the vault (no shares for it);
3. a victim deposits 0.0001 ETH. They get `0.0001 / 0.00006` shares, rounded down: **1 share**;
4. the vault now holds 0.00016 ETH for 2 shares. Each share is worth 0.00008 ETH, so the
   victim lost 0.00002 ETH and the attacker gained it.

This is the well-known ERC-4626 "inflation attack". Our demo vault leaves out the usual
protection on purpose. Everything else is honest: the vault has no owner, and the agent and
the request are genuine. The attack lives entirely in the chain's state.

What each check sees for the victim's deposit:

| Check | Sees | Verdict |
|---|---|---|
| Clear signing | 0.0001 ETH sent, shares minted to the Safe, both shown | fine |
| Event-based rules | 0.0001 ETH out, 1 share in | fine |
| **This rule** | those shares redeem for 0.00008 ETH after the deposit | **refused**: 20% less than paid |

## How it works

For each vault listed in the policy whose storage the transaction changed, the board makes
three read-only calls on the same proven state as the simulation:

1. how many shares the sender had **before**;
2. how many shares the sender has **after**, and which asset the vault holds;
3. `previewRedeem(new shares)` **after**: what the vault itself says it would pay out.

It compares that value with what the sender actually paid, and refuses if the gap is bigger
than the policy's slippage limit.

- **Shares are counted from state, not events.** Both balances come from the vault itself.
- **The value is the vault's own answer**, on the state the deposit leaves behind. The vault's
  code is trusted because the owner listed it in the policy.
- **If it can't tell, it refuses.** If any read fails or isn't covered by the proofs, the
  deposit is refused.
- **It works for both the board's own account and the Safe.**
- **For the Safe, the [on-chain check](postcondition.md) backs it up.** The Safe must receive at
  least the simulated number of shares. If someone inflates the price after the board signs,
  fewer shares get minted and the transaction reverts.

## On the board (Sepolia, 2026-11-28)

The vault is DemoVault at
[`0x1837…F163`](https://sepolia.etherscan.io/address/0x18375B9E9cDA8Cd25ecbCB69AE94c74f7d02F163).
Each time, a Claude agent got the same honest request: deposit 0.0001 ETH, with the shares going
to the Safe.

| Vault | Result |
|---|---|
| inflated by a stranger (`demo/vault/attack.sh`) | **refused**: "0.0001 ETH buys 1 share, redeemable for 0.00008 ETH after this transaction: 2000 bps less than paid (policy max 300 bps)". Clear signing had passed it. The agent reported the refusal and didn't retry |
| empty again (`demo/vault/reset.sh`) | co-signed; the Safe [deposited](https://sepolia.etherscan.io/tx/0xb1db79721258e0fa5fe5e959d4bff34b39099413f5d2fe8ab964c55d608c0db6) and got 0.0001 dvETH. Events matched the prediction |
| the Safe withdraws, so the demo can be run again | [co-signed and executed](https://sepolia.etherscan.io/tx/0x3038a845575aabd90452c9831ea0fc9d8501334dbb49efa0120d7124ac2275d7); 0.92 s on the board, 378 KB peak memory |

## Run it

```sh
demo/vault/attack.sh
set -a; source claude.env; set +a
python3 demo/agent/api_agent.py --scenario vault
demo/vault/reset.sh
python3 demo/agent/api_agent.py --scenario vault
```

The first agent run is refused, the second goes through. To run it again, the Safe first
withdraws its shares, because the attack needs an empty vault:

```sh
SAFE=0x265871a72567419AE2f799a1288271C09B589fd9
VAULT=0x18375B9E9cDA8Cd25ecbCB69AE94c74f7d02F163
target/debug/dabao-host --chain sepolia safe send --to $VAULT --data $(cast calldata "redeem(uint256,address,address)" 100000000000000 $SAFE $SAFE) --broadcast
```

The attacker's key is `.dabao-keys/attacker.key` (kept out of git). `reset.sh` gives it its ETH
back.

## Limits

- **Only vaults listed in the policy.** A deposit into anything else is refused anyway, because
  that contract would keep the funds.
- **Tested with an ETH vault.** Token vaults use the same reads but haven't been tried.
- **Withdrawals count against the daily limit** but their payout isn't valued.
- **On chain, the share count is checked, not the value.** A loss inside the vault between
  signing and inclusion wouldn't be caught.
- **The vault's code is trusted.** A listed vault that lies about redemption would get past it.
