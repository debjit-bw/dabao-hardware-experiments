# Verified simulation: one transaction on proven state

Before it signs, the board runs the transaction itself, in revm, on Ethereum state it has proven.
It doesn't trust an RPC node's simulation, and it doesn't trust the host that talks to it. This
page explains what the host sends, how the board checks it, and why that fits in a chip with
2 MiB of RAM.

Code: `crates/verified-sim` (the simulator; no Xous code, so it also runs on a laptop),
`host/dabao-host` (witness building), `crates/verifier` (runs it on the board). Where the trusted
state root comes from: [light-client.md](light-client.md). What the results are turned into:
[effects-inspector.md](effects-inspector.md).

## One transaction, not a block

The board never receives a block. It gets the **parent block's header** (about 600 bytes) and
proofs for **only the state this one transaction touches**. The header's state root commits to
all of Ethereum's state after that block, so a Merkle proof against it proves any account or
storage slot without the rest. The parent block's transactions are not needed: their effect is
already in that root.

| What the host sends (`sim_types::SimInput`) | Size | How the board checks it |
|---|---|---|
| Parent header (RLP) | ~600 B | `keccak(header)` must equal the execution block hash proven by the sync committee's signature ([light-client.md](light-client.md)) |
| Beacon header proof | small | BLS signature by 2/3 of the committee, SSZ branch to the execution block hash |
| Trie nodes (`state`) | most of the request | each one must hash-link up to the header's state root, or it is never read |
| Contract code (`codes`) | varies | looked up by the code hash in the proven account; other code is never read |
| Key preimages (`keys`) | small | addresses and slots, used to find the right trie paths |
| Transaction and next block's context | small | the block number and timestamp must follow the parent; the rest is the host's (see Limits) |

A full mainnet block would need a witness for the state touched by every transaction in it. We
haven't measured one, but it would be megabytes, and the board's limit is 192 KiB per request.
One transaction at a time is what the signer needs anyway.

## How the host builds the witness

`dabao-host` does this for every request (`send-tx`, `safe send`, `build`):

1. Take the newest block the sync committee signed, from the beacon node.
2. Ask the RPC node `eth_createAccessList` for the transaction at that block: every account
   and storage slot it reads or writes. Add the sender, the recipient and the block's
   beneficiary.
3. For each account: `eth_getProof` with its slots (the account proof plus a storage proof per
   slot), and `eth_getCode`. The host checks the code against the proven code hash before
   sending it, but the board checks it again.
4. Pack the deduplicated trie nodes, the code, the key preimages, the header, the light-client
   proof and the transaction into one RLP `SimInput`, and send it over USB.

The RPC node is not trusted. If it leaves something out of the access list, the board can't
read it and refuses (next section). If it sends wrong proofs or code, they don't hash to the
root and are never read.

## How the board checks it and runs it

`verified_sim::sim::simulate_then` (`crates/verified-sim/src/sim.rs`):

1. Decode the header and take its `state_root`. (The verifier has already checked the header
   against the light client.)
2. Build a sparse trie from that root with `tries::zeth::SparseState` from
   [paradigmxyz/stateless](https://github.com/paradigmxyz/stateless). It indexes the witness
   nodes by their keccak hash and follows links down from the root. A node that no proven
   parent points to is unreachable.
3. Run revm 43 over a database backed by that trie. An account, slot or code the witness
   doesn't cover is a **database error**, never "empty" or zero. The transaction fails with
   `MPT: unresolved node access` or `not in witness`, and nothing is signed.
4. Collect the result: success, gas, return data, logs, and every touched account's balance,
   nonce and storage before and after. `effects.rs` turns these into effects.
5. Optionally run follow-up calls on the state before or after the transaction: the Safe's
   owners and nonce, the postcondition's own test ([postcondition.md](postcondition.md)), the
   vault reads ([vault-value.md](vault-value.md)). They read the same proven state, with the same
   fail-closed rule.

`BLOCKHASH` works only for the parent block. Any other block hash fails closed.

The fork rules (which EVM version applies) come from `chainspec.rs`: mainnet's and Sepolia's
schedules, without reth's 690 KB genesis file.

### What the tests prove

`crates/verified-sim/tests/weth.rs`, on a real mainnet WETH transfer:

- **Dropping any one witness node** either fails or gives exactly the full-witness result. It
  never silently produces a different outcome. (Some nodes are unneeded, because the host
  over-fetches.)
- **Changing one byte in any node**: same property.
- **A wrong state root** in the header is rejected.

`tests/sepolia.rs` replays five transactions the board signed and requires the gas and log
counts seen on chain. `tests/swap.rs` checks that real mainnet swaps are fully explained.

## Fitting in 2 MiB

The chip has 2 MiB of SRAM, shared by every process. Xous caps a process's heap at 512 KiB; the
verifier raises its own cap to 1.5 MiB. Measured on the board:

| Request | Input | Peak heap | Time on the chip |
|---|---|---|---|
| WETH transfer (mainnet) | 23 KB | 402 KB | 44 ms simulation |
| Wrap, all checks (Sepolia) | 17 KB | 116 KB | 0.84 s |
| Uniswap swap (Sepolia) | 117 KB | 436 KB | 124–129 ms simulation |
| Safe vault deposit or redeem, all checks | 98 KB | 378–390 KB | 0.92 s |
| Safe swap, all checks | 161 KB | 557–573 KB | about 1 s |

"All checks" includes the light client's ~0.7 s. Keccak runs on the chip's hash engine
([hash-engine.md](hash-engine.md)).

Three changes made the larger requests fit:

- **No preallocated call frames.** revm's default builder reserves 8 frames with a 32 KiB stack
  each (256 KiB). The simulator starts with an empty frame stack, which grows only as deep as
  the transaction calls.
- **Code is moved, not copied.** Each contract's code leaves the witness when revm first loads
  it, so the board never holds two copies.
- **The transport streams the request** into the buffer it lends the verifier, instead of
  assembling a copy first.

Running out of memory aborts the verifier and needs a reset, and free RAM can't be probed
safely (Xous maps memory lazily). So the verifier refuses requests over **192 KiB** up front.
That limit was raised from 140 KiB only after the 161 KB Safe swap was measured on the board.

## How we got here

The plan was to run reth's stateless block validation, which verifies a witness and executes a
whole block. The first experiment (`crates/engine-spike`) did run it on the board: a small
test block from the Ethereum test suite, validated in 27 ms with 360 KB of heap, output
identical to the expected one. But a signer needs one transaction, not a block, and a real
mainnet block's witness wouldn't fit. So `verified-sim` keeps the witness trie from that
project and runs a single transaction with revm directly. At that stage the verifier was 685 KB
of code, against 1.04 MB for the full stateless validator.

## Limits

- **The host picks part of the next block.** Base fee, gas limit, beneficiary and prevrandao
  aren't checked against the parent. A contract that branches on them can behave differently
  on chain. Only the block number and the timestamp are bound (GUIDE hole G).
- **The state is the parent block's.** By inclusion, the chain has moved on. Safe transactions
  get an on-chain postcondition for this ([postcondition.md](postcondition.md)); the board's own
  transactions don't (hole I).
- **Accounts with EIP-7702 delegation** fail closed: the host doesn't fetch the delegate's proof
  and code (hole S).
- **Calls only.** Contract creation isn't supported.
- **192 KiB per request.** Big swaps with many pools or large contracts may not fit.
