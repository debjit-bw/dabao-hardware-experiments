# Ethereum's hash on the chip's hash engine

Ethereum uses one hash for almost everything: **Keccak-256**. Every Merkle proof the board
checks and every `KECCAK256` the EVM runs needs it. The Baochip has a hardware hash engine,
and we found a way to make it do Keccak. The light client's SHA-256 runs on it too. On the
board, simulating a swap got 37% faster.

Code: `crates/sce-hash` (driver, self-test, software fallback), `crates/hash-bench` (test
image: correctness checks and timings).

## Keccak hiding behind "SHA3"

The chip's documentation lists the engine's modes as SHA-256, SHA-512, RIPEMD, BLAKE2/3 and
SHA3. Keccak-256 isn't quite SHA3: both use the same core scrambling step (the Keccak
permutation), but they pad the last block of input differently. So a SHA3 engine is only
useful for Ethereum if it leaves the padding to software.

Because the chip is open, we could read its design (the RTL,
[baochip/baochip-1x](https://github.com/baochip/baochip-1x),
`rtl/modules/crypto_hash/rtl/hashcore_sha3.sv`). It does leave it to software. In "SHA3" mode
the engine loads the 200-byte state, runs the 24 rounds of the permutation, and writes the state
back. No padding, nothing else. It's a raw Keccak permutation.

So our driver does the light work in software (padding, mixing each block of input into the
state) and every permutation, the expensive part, on the engine.

The order of the words in the engine's memory wasn't documented. We found it by running the
engine on an all-zero state and comparing with the official published result.

## Making it safe to rely on

- **Self-test at every boot.** The permutation must match the published test value, and both
  Keccak-256 and SHA-256 must match software on 25 input lengths chosen around every block
  boundary. The engine is used only if everything passes; otherwise hashing stays in software.
- **Fallback.** If the engine ever doesn't answer in time, it's switched off until the next
  boot and software takes over. A wrong hash can't slip through: the self-test checks the
  engine first, and a wrong hash would break the Merkle proof anyway.
- **Only the verifier can use it.** The verifier claims the engine's memory at boot, and Xous
  then refuses it to every other program.
- **Every Keccak goes through it.** The Ethereum library we use (alloy) lets a platform plug in
  its own Keccak. We plug in the engine on the board, so the Merkle proofs, the EVM and our own
  code all use it. Laptop builds keep the software version.
- `dabao-host status` shows which is in use and the self-test result.

## Measured on the board (2026-11-26)

Every result was first checked against software: over 200 random inputs, no mismatches.

| Hash | Software | Engine | Speedup |
|---|---|---|---|
| SHA-256, 1 KiB | 362 µs | 111 µs | 3.3× |
| SHA-256, 16 KiB | 5,067 µs | 1,277 µs | 4.0× |
| Keccak-256, 32 B | 172 µs | 103 µs | 1.7× |
| Keccak-256, 532 B (a typical Merkle node) | 605 µs | 338 µs | 1.8× |

The whole verifier, same inputs, same day:

| Request | Software | Engine | Change |
|---|---|---|---|
| Simulate a Sepolia swap (117 KB of proofs) | 201 ms | 124–129 ms | −37% |
| Co-sign a Safe payment | 979 ms | 918 ms | −6% |
| Sign a payment from the board's account | 835 ms | 826 ms | −1% |

The results are identical: the swap still uses exactly 252,708 gas, a tampered proof is still
rejected, and signed transactions
[landed](https://sepolia.etherscan.io/tx/0x6596492c1c4dd16615c404f67d21b9169884d7e31a301202cebe0ce1829f07a3)
matching the board's prediction. Signing barely moves because about 0.7 s of it is the light
client's signature check, which isn't hashing.

## What could be faster

Most of the time per permutation goes into moving the state in and out over the bus, not the
rounds themselves. The crypto block has its own DMA that could do that copying; we haven't
tried it yet.

Also on the chip: AES (we have nothing to encrypt) and a public-key engine, which we tried for
the light client ([pke.md](pke.md)). There's no hardware for Ethereum's signature curve
(secp256k1), so signing stays in software.

## Reproduce

```sh
SERVICE=hash-bench GENERIC_HID=0 scripts/build-device.sh dabao-console
scripts/flash-and-log.py --until "HASH DONE" vendor/xous-core/target/riscv32imac-unknown-xous-elf/release/{loader,xous,apps}.uf2
```

It's a test image without the signer, so flash the normal image again afterwards.
