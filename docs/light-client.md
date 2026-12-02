# Light client: how the board knows a block is real

Everything the board checks rests on one block header: its state root is what every Merkle
proof is checked against. If the laptop could hand over any header it liked, it could invent a
world where a drain looks like a harmless transfer. It could also set the clock that the daily
spending limits run on.

So the board checks the header itself. It signs only on a parent block that Ethereum's **sync
committee** signed: 512 validators, picked at random, who sign each new block.

Code: `crates/light-client` (the protocol, tested on a laptop), `crates/verifier/src/lc.rs`
(state on the board), `host/dabao-host/src/lc.rs` (the laptop only fetches; the board verifies
every byte).

## How it works

**1. One hash in the firmware.** The firmware carries the hash of one sync committee (Sepolia,
period 1419), taken from a finalized checkpoint and cross-checked on two independent beacon
nodes. That's the only thing the board trusts from the start.

**2. Loading the committee after each boot.** The laptop uploads the committee's 512 public
keys (25 KB). The board accepts them only if they hash to the trusted value, then unpacks them
into RAM. That takes about 7 seconds.

**3. Following the chain.** About every 27 hours a new committee takes over. The old one signs
a block whose state names the new one, and the laptop passes along that signature with a Merkle
proof. The board checks both, then saves the new committee's hash in RRAM. So the firmware
pins only the first committee, and the board follows the chain from there.

**4. Every transaction.** The request carries:

- a beacon block header, signed by the current committee;
- a Merkle proof that the beacon header contains a particular execution block hash;
- the execution block header itself (about 600 bytes).

The board checks that:

- at least 2/3 of the committee signed (one BLS signature check, about 0.7 s on the chip);
- the Merkle proof is valid;
- the header the laptop sent hashes to exactly that block hash;
- the simulated block is the next one: number + 1 and timestamp + 12 s. This gives the board
  **trusted time** for its daily limits;
- the block isn't older than the newest one it already signed on. This **ratchet** is saved in
  RRAM, so a laptop can't roll the board back to an old state after a reboot.

Without a valid proof, the board still simulates (for a look) but signs nothing.

## On the board (Sepolia, 2026-11-22)

| What we tried | Result |
|---|---|
| `lc-sync` after boot | committee accepted, loaded in 6.85 s (7.7 s with the upload) |
| send 0.000001 ETH on a proven block (494 of 512 signed) | signed and [sent](https://sepolia.etherscan.io/tx/0x6decc669b56d83caf0e46f639aa4f36828f8581b989aefc003b6a0a2e303c43c); gas and logs matched the board's prediction. 848 ms on the board, about 0.7 s of it the light client |
| the same, without the proof | refused: "no light-client proof" |
| the same, replaying an older real proof | refused: "older than the newest verified" |
| Safe co-sign 0.00001 ETH | co-signed and [executed](https://sepolia.etherscan.io/tx/0x72ab8426f6eb97cffdcb1b96285f167cf6ebf54a213d7b8b0164ca2caf73ff5b), logs matched, 850 ms |

The laptop tests use real Sepolia data. They check that a real hand-over verifies, and that a
forged next committee, a tampered header, a faked extra signer or too few signers all fail.

## What it assumes

- **Most of the committee is honest.** If 2/3 of 512 randomly chosen validators sign a fake
  block, the board believes it. This is the standard assumption for every Ethereum light
  client.
- **"Newest" is relative.** The board has no clock of its own. It knows a block is real and
  not older than the last one it used, not that it's the very latest.
- **Only the parent header is proven.** The next block's base fee, gas limit and a few other
  fields come from the laptop (see [verified-simulation.md](verified-simulation.md)).
- **Sepolia only, for now.** Other chains need their own anchor and fork data.
- **After months offline** the board would need a fresh anchor in its firmware, like any
  proof-of-stake light client.
- Beacon data comes from Lodestar's public Sepolia node. The node isn't trusted: all it can do
  is withhold data.
