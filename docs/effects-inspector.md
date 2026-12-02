# Effects inspector: from raw changes to "what this transaction does"

A [simulation](verified-simulation.md) gives raw facts: every event, and every account's
balance and storage before and after. That's too low-level for a person or a rule. The effects
inspector turns it into a short list like "0.000438 ETH out, 13.40 TOKEN in", "allowance
granted to X" or "ownership moved to Y".

The [ERC-7730 check](clear-signing.md) and the [policy](policy.md) both work from this list.

Code: `crates/verified-sim/src/effects.rs`. It runs inside the verifier on the board and has its
own tests on the laptop.

## What it recognises

| Effect | Comes from |
|---|---|
| Gas fee | gas used × gas price |
| ETH in / out | each account's ETH balance change (gas and tips taken out) |
| Token transfers and approvals | ERC-20 `Transfer` / `Approval` |
| NFT transfers and approvals | ERC-721 events, `ApprovalForAll`, ERC-1155 `TransferSingle` |
| Permit2 approvals | Permit2's `Approval` / `Permit` |
| Ownership changes | `OwnershipTransferred` |
| Proxy upgrades | EIP-1967 `Upgraded` / `AdminChanged` |
| Wrapping and unwrapping | WETH-style `Deposit` / `Withdrawal` |
| Swaps | Uniswap v2 and v3 `Swap` events |
| **Net gain / loss** | the sender's total per asset: "you pay X, you get Y" |
| **Unexplained storage** | a contract whose storage changed but that emitted no recognised event |

Events are recognised only if their shape is exactly right. A malformed event isn't trusted.

## The rule that keeps a partial list safe

Nothing is dropped quietly. An unknown event, a token that moves balances without saying so,
a protocol we don't support: all of these show up as **unexplained storage** on that contract,
and the checks treat it as a reason to refuse. So when the inspector doesn't understand
something, the board says no rather than guessing.

Swaps needed extra work. A Uniswap pool rewrites its own price data, and a router may wrap ETH
along the way. At first both showed up as unexplained, so every swap was refused. Recognising
swaps, pool bookkeeping and wrapping fixed that.

## Checked against real transactions

- A mainnet WETH transfer: the gas fee, one token transfer, and the sender down 1 WETH.
- A mainnet Uniswap swap, ETH to a token: nothing unexplained; the sender paid ETH and got
  13.40 of the token.
- An exact replay of a mined mainnet swap (token to USDC, through a proxy contract): status,
  gas (124,255) and all 3 events **identical to the real receipt**.

On the board the effects matched the laptop's exactly:

| Request | Size | Time on the board | Peak memory |
|---|---|---|---|
| WETH transfer | 23 KB | 44 ms | 420 KB |
| Uniswap swap | 94 KB | 165 ms | 594 KB |
| Swap replay | 131 KB | 218 ms | 699 KB |

These were the first board runs. Later memory fixes brought a swap down to 436 KB (see
[verified-simulation.md](verified-simulation.md)). Most of the round trip is USB, at about
28 KB/s.

## Limits

- **Events are claims.** They come from real code running on proven state, but a malicious
  contract can emit a `Transfer` it never made.
- **One recognised event explains all of that contract's storage changes.** A token that
  emits a real transfer and also quietly changes an allowance wouldn't be flagged.
- **No call tree yet.** Calls into unknown code show up only through the storage and balances
  they change.
- **Not covered yet:** Uniswap v4, ERC-1155 batch transfers, EIP-7702 delegations. These show up
  as unexplained storage, so they're refused.
