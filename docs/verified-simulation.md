# Verified simulation: running one transaction on proven state

Before it signs, the board runs the transaction itself, in an EVM ([revm](https://github.com/bluealloy/revm)),
on Ethereum state it has proven. It doesn't trust an RPC node's simulation, and it doesn't
trust the laptop it's plugged into.

Code: `crates/verified-sim` (the simulator; it also runs on a laptop), `host/dabao-host`
(builds the proofs), `crates/verifier` (runs it on the board).

## One transaction, not a whole block

The board never receives a block. It gets:

- the **parent block's header** (about 600 bytes), proven by the [light client](light-client.md);
- **Merkle proofs for just the accounts and storage slots this transaction touches**;
- the code of the contracts it calls;
- the transaction itself.

A block header contains a **state root**: one hash that commits to all of Ethereum's state.
A Merkle proof shows that one account or storage slot is part of that state, without needing
the rest. So a few proofs are enough to run one transaction, and the parent block's own
transactions aren't needed at all: their effect is already in the root.

A whole mainnet block would need proofs for everything every transaction in it touched. That
would be megabytes (we haven't measured it), and the board takes at most 192 KiB per request.
A signer only needs one transaction anyway.

## How the laptop gathers the proofs

1. Take the newest block the sync committee signed.
2. Ask an RPC node which accounts and slots the transaction will touch
   (`eth_createAccessList`).
3. Fetch a Merkle proof for each (`eth_getProof`), and the contract code.
4. Pack it all into one request and send it over USB.

The RPC node isn't trusted. If it leaves something out, the board can't run that part and
refuses. If it sends a wrong proof or wrong code, the hashes don't match and the board never
uses it.

## What the board does

1. Take the state root from the proven header.
2. Rebuild just the part of the state tree the proofs cover. Every piece has to hash up to the
   root, or it's never read.
3. Run the transaction in revm on that state. If it reads an account, slot or contract that
   wasn't proven, that's an **error**, never "zero" or "empty". Nothing gets signed.
4. Record the result: success or revert, gas, events, and every changed balance and storage
   slot. The [effects inspector](effects-inspector.md) turns these into readable effects.
5. If needed, run extra read-only calls on the same proven state: the Safe's settings, the
   [postcondition](postcondition.md) check, the [vault](vault-value.md) value.

## How we know it's safe

The tests use a real mainnet WETH transfer (`crates/verified-sim/tests/weth.rs`):

- remove any one proof piece, and the result is either an error or exactly the same as before.
  It never silently changes;
- change one byte in any piece: same thing;
- a wrong state root is rejected.

Other tests replay five transactions the board signed on Sepolia, and require the same gas and
events seen on chain.

## Fitting in 2 MiB of RAM

The chip has 2 MiB of RAM, shared by everything. Measured on the board:

| Request | Size | Peak memory | Time on the chip |
|---|---|---|---|
| WETH transfer (mainnet) | 23 KB | 402 KB | 44 ms to simulate |
| Wrapping ETH, every check | 17 KB | 116 KB | 0.84 s |
| Uniswap swap (Sepolia) | 117 KB | 436 KB | about 125 ms to simulate |
| Safe vault deposit, every check | 98 KB | 378–390 KB | 0.92 s |
| Safe swap, every check | 161 KB | 557–573 KB | about 1 s |

"Every check" includes about 0.7 s for the light client. Hashing runs on the chip's
[hash engine](hash-engine.md).

Three changes made the bigger requests fit:

- revm normally reserves 256 KiB up front for nested calls; ours grows only as deep as the
  transaction actually goes;
- each contract's code is moved into the EVM when first used, not copied;
- the USB process hands the request over by remapping memory pages, not copying them.

Running out of memory would crash the verifier, and Xous can't safely report free memory. So
the board refuses requests over **192 KiB** up front. We raised that from 140 KiB only after
measuring a 161 KB request on the board.

## How we got here

The first plan was to run reth's "stateless" mode, which checks and runs a whole block. It
worked on the board (`crates/engine-spike`): a small test block in 27 ms. But a real block
wouldn't fit, and a signer needs one transaction. So we kept the proof-checking part and run
one transaction in revm directly.

## Limits

- **Part of the next block comes from the laptop**: base fee, gas limit, block producer and
  randomness. Only the block number and time are checked.
- **The state is from the parent block.** By the time the transaction lands, things may have
  moved. Safe transactions get an [on-chain check](postcondition.md) for this.
- **Accounts with EIP-7702 delegation** don't work yet: the laptop doesn't fetch the extra
  proofs, so the board refuses.
- **Calls only**: no contract deployment.
- **192 KiB per request.**
