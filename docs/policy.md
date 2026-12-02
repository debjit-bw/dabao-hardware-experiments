# Signing policy: the owner's rules

Before it signs, the board runs three checks:

1. **Simulation:** the proofs check out and the transaction succeeds
   ([verified-simulation.md](verified-simulation.md)).
2. **Clear signing:** everything it does is shown ([clear-signing.md](clear-signing.md)).
3. **Policy** (this page): the owner's own rules.

Clear signing asks "does the user see what this does?" The policy asks "even if they do, is
the board allowed to do it?" This is what stops a fooled AI agent that proposes a perfectly
well-displayed payment to the wrong address, or too much of it.

Code: `crates/policy` (the rules), `policy/policy.json` (the policy itself),
`crates/verifier/src/counters.rs` (spending counters).

## The rules

| Rule | Refused when |
|---|---|
| **Chain** | the chain has no policy (the demo covers Sepolia only) |
| **Daily limit** | today's spending plus this transaction's would go over the asset's limit |
| **Assets without a limit** | the transaction spends an asset that has no limit, or sends or approves an NFT |
| **Network fee** | the most this transaction could pay in gas is over the cap |
| **Slippage** | a swap's shown minimum is more than the allowed percentage below what the simulation got |
| **Who may be called** | the transaction calls a contract that isn't on the list |
| **Who may be paid** | money goes to an address that isn't the sender and isn't on the list |
| **Swaps** | a swap pays out to anyone but the sender, or the sender gains nothing |
| **No leftovers** | the called contract ends up keeping the funds (a router anyone can sweep). Wrapping ETH and deposits into a listed vault are fine |
| **Vault deposits** | the vault shares gained are worth noticeably less than what was paid, measured on the state after the transaction ([vault-value.md](vault-value.md)) |

## How spending is counted

Spending is measured from the **simulated effects**, not from the transaction's data. So a
router, a multicall or a call buried several levels deep can't hide it. For each asset it
adds up:

- what the sender loses overall;
- every allowance the sender grants, **at its full amount**. An allowance is permission to
  spend, so an unlimited approval breaks any limit;
- for ETH, the **highest** possible network fee, not the expected one.

## Why it can be trusted

- **It's in the firmware.** The policy is compiled into the firmware (229 bytes). There is no
  way to change it at runtime; changing it means building and flashing a new image.
- **Spending survives resets.** The daily counters are kept in the chip's RRAM, which holds
  data without power. Only the signer process can reach that storage, and it serves the
  counters only to the verifier.
- **The counter is written before signing.** A crash in between can over-count, never
  under-count. If the counters can't be read or written, nothing is signed.
- **The day comes from the chain.** It's taken from the proven block's timestamp
  ([light-client.md](light-client.md)), so the laptop can't move the clock forward to reset
  the limits.
- **Signed means spent.** The board can't know whether a signed transaction gets sent, so it
  counts it either way.

## The demo policy (Sepolia)

```
max network fee 0.002 ETH; max slippage 3%; assets without a limit refused
may call: Uniswap SwapRouter02, WETH, DemoPayRouter, DemoVault
may be paid: the sender itself, the burn address 0x…dEaD
vaults: DemoVault
daily limits: 0.005 ETH, 0.002 WETH, 1 USDC, 0.002 dvETH
```

`dabao-host policy` prints the policy the board is running and what's been spent today. Every
signing request prints the policy's notes ("ETH: 0.00103 ETH this tx, 0.00103 ETH of
0.005 ETH today") and anything it refused.

To change the rules, edit `policy/policy.json`, run `scripts/compile-descriptors.sh`, rebuild
and flash. Amounts are in normal units ("0.005" ETH, "1" USDC).

## On the board

Refused, each for the right reason: swap output sent to the router or to someone else, ETH left
in the router, 10% slippage, plain ETH sent to a contract, a drain, going over the daily limit.
An honest swap with 1% slippage was
[signed and sent](https://sepolia.etherscan.io/tx/0xb159926d83387255111ddf583c80ffb6f2c8d75e471a7b58f6bb3ca1386f71f4),
and gas and events matched the prediction.

## Limits

- Reordering the limits in the file resets today's counters (they're stored by position).
- Days are calendar days in UTC, not rolling 24 hours.
- Approve-then-swap counts twice: once for the approval, once for the transfer. That errs on
  the safe side.
- **Next:** rules written as EVM code. The board already runs revm, so the policy itself could
  become a small contract the board runs over the effects, instead of fixed rules with
  settings.
