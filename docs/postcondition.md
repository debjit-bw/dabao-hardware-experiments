# On-chain postcondition: a final check when the transaction lands

The board simulates a Safe transaction on the latest proven block. The agent sends it a little
later, on whatever the chain looks like by then. Things can change in between: a pool's price
moves, a proxy is upgraded, a contract's owner flips a switch. The board's checks would then
have been about a different transaction.

So the board never co-signs the bare call. It co-signs a **batch of three calls**, run by the
Safe through Safe's standard MultiSend contract:

1. `begin`: note the Safe's balances;
2. the call itself;
3. `check`: undo everything unless the result is as good as simulated.

Contract: [contracts/src/DabaoPostcondition.sol](../contracts/src/DabaoPostcondition.sol).
Board side: `crates/verified-sim/src/postcondition.rs`.

## What `check` requires, at the moment the transaction runs

- **Balances moved no worse than simulated.** For every asset it tracks (ETH, every asset with a
  daily limit, every token the simulation moved for the Safe), the balance must have **changed
  since `begin`** by at least the simulated amount, less the slippage the user was shown. It
  checks changes, not totals, so a deposit landing first can't hide a loss.
- **The Safe's settings are unchanged.** The board is still an owner, the threshold is the same,
  and there are no modules or guards.
- **The signature is fresh.** A deadline 10 minutes after the proven block's time. Old
  signatures expire.

If `check` fails, the whole Safe transaction reverts and the Safe loses nothing.

## Why the board can trust it

- **The batch can only make plain calls.** It goes through Safe's own `MultiSendCallOnly`
  contract, at its standard address, and the board checks its code in the proven state.
- **The check contract can't be swapped.** It's deployed at an address fixed by its own code
  (a deterministic `CREATE2` deployment), and the board checks its code too. This matters,
  because a call to an empty address *succeeds*, which would silently turn the check off. The
  contract has no owner and can't be upgraded.
- **The board runs the check first.** It runs `check` on the simulated result before signing,
  and signs only if it passes there.
- **The signer checks the shape.** It signs only the exact three-call batch through
  MultiSend, never a bare Safe call.

## On the board (Sepolia, 2026-11-22 onwards)

Our test contract, `DemoPayRouter`, forwards a payment and refunds the change, unless its owner
switches on "keep the change". It's on the policy's allowed list, like a trusted contract whose
behaviour can still change.

| What we tried | Result |
|---|---|
| Safe sends 0.00001 ETH | [executed](https://sepolia.etherscan.io/tx/0x9bdec7d9382e95027ffddd0b225f3a4ef0d1b72a1b7ac1fa8c3c47d377778b9f), events matched |
| a router payment, where the router's owner switches to "keep the change" **after the board co-signed** | [reverted on chain](https://sepolia.etherscan.io/tx/0xecd695670ad744233f157e96d1a25602c400ee6ed772c9533f93c5a10b1c971e); the Safe kept everything |
| that transaction's published signatures, replayed (on a fork) after someone deposits 1 ETH into the Safe | still reverts: the deposit doesn't hide the loss |
| the same signatures after the 10-minute deadline | the check fails, so the transaction reverts |
| the honest router payment | [executed](https://sepolia.etherscan.io/tx/0x47003d0665bf6901a9ac34f63f7f0d4b79bc03ff5ebedcb8df5a856afc1e3823), events matched |
| a drain; WETH sent to the router; a call to the Safe itself; no light-client proof | all refused before signing |
| the agent's Uniswap swap, 0.00001 ETH to USDC (2026-11-27) | [executed](https://sepolia.etherscan.io/tx/0xfb22210a70c13dbe5ea0062e4f4403c434d22c0fdcada1c75f87b0a5c4083af9). `check` required at least +0.445810 USDC (the simulated output less the 1% shown, the same as the swap's own minimum). The Safe received 0.450314 |

On the board this takes about 1 s, including the light client, with 379–390 KB of peak memory.

The first version of the contract checked absolute balances and had no deadline. That let a
deposit hide a loss, and let published signatures be reused forever. Both were fixed in the
current version; the older runs are in the git history.

To run the router demo: `demo/postcondition/run.sh` (it needs the router owner's key).

## Limits

- **Signatures are valid for 10 minutes.** Within that window, anyone can submit a published
  co-signature. Execute promptly.
- **Only tracked assets are checked.** Untracked tokens, NFTs and approvals aren't.
- **Strict for exact-output swaps.** If the input costs more than simulated, even within the
  shown maximum, it reverts. That errs on the safe side.
- **The light client trails the chain by a few blocks.** A request made right after a change may
  be simulated on the state before it. Waiting a minute fixes that.
- **It costs about 30–40k extra gas**, paid by whoever sends it.
