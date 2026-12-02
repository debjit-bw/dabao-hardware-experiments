# How this project uses the Baochip

This page goes through what the Baochip-1x offers, following the hackathon's own list, and
says what we use and how. "Measured" means shown on our board. "From the RTL" means read in
the chip's published design.

The design we read is [baochip/baochip-1x](https://github.com/baochip/baochip-1x): `main`,
which tracks the newer A1 chip, and the `tapeout-a0` tag. **Our board's chip is the earlier
A0.** Where the two differ, this page says so.

## Summary

| The chip offers | What we do with it |
|---|---|
| **MMU and Xous processes** | The core of the design: three isolated processes (USB parser, verifier, signer). The signer is process 3, the one the storage hardware trusts |
| **RRAM (4 MiB, on chip)** | The ~1 MB verifier runs straight from it. Spending counters, the light client's state and the key survive resets in it |
| **TRNG** | The signing key is generated on the chip |
| **Hash engine** | Ethereum's Keccak-256 runs on it (found by reading the RTL), and so does SHA-256. 37% faster swap simulation |
| **BIO** | Found that any program could use it to read all memory, proved it, and fixed it |
| **Open RTL** | Read the hash engine, the storage controller, the BIO's memory filter and the PKE, and checked what we read against the board |
| **Key store** | The signer is the trusted process; a hardware-protected key is designed and built ([custom-boot1.md](custom-boot1.md)) |
| **Public-key engine** | Reverse-engineered from the RTL; on our board it doesn't finish a job ([pke.md](pke.md)) |
| IRIS, glitch sensors, security mesh | not used |

## The MMU and Xous: an app that needs the MMU

This is the heart of the project. The board runs three separate processes, each in its own
memory space:

1. **transport** reads USB messages from the laptop. It's the part most open to attack, so
   it's untrusted and holds nothing secret.
2. **verifier** runs the light client, the Merkle-proof checks, the EVM, the clear-signing
   check and the policy. About 1 MB of code.
3. **signer** holds the key and signs only what the verifier approved.

A bug in the USB code can't read the verifier's memory or the key. Measured on the board, we
also rely on:

- **Lending memory instead of copying it.** The transport writes a request (up to 192 KiB)
  into a buffer that Xous then hands to the verifier by remapping the pages. With 2 MiB of RAM
  shared by everything, that matters.
- **Per-process memory limits.** Xous caps each process at 512 KiB; the verifier raises its own
  cap to 1.5 MiB, so a runaway transport can't starve it.
- **One owner per page.** Xous gives each physical page to one process at a time. The signer
  claims the storage slots and the storage controller at boot, so no other process can map
  them. A test process asking for them is refused.

On a microcontroller without an MMU, all three would share one memory space, and a USB bug
would expose the key.

## RRAM

- **Code runs straight from it.** The ~1 MB verifier is too big for the apps area, so it ships
  in the system image and runs from RRAM, with no external flash.
- **State that survives a reset:** the daily spending counters (measured: a cold reset doesn't
  refill the budget), the light client's position (so a laptop can't roll it back to an older
  block after a reboot), and the signing key.

## TRNG

The key is generated on the board at first boot from the chip's ring-oscillator random
number generator, mixed through SHA-256 (`crates/signer/src/store.rs`). It never leaves the
board.

## Crypto: the hash engine

The chip's hash engine lists "SHA3" among its modes. Reading the RTL showed that this mode is a
raw Keccak permutation with the padding left to software, so Ethereum's Keccak-256 can run on
it. Every Merkle proof check and every EVM `KECCAK256` goes through it, and so does the light
client's SHA-256. It's self-tested at every boot, with software as a fallback. Simulating a swap
went from 201 to about 125 ms with identical results. Details: [hash-engine.md](hash-engine.md).

There's no hardware for Ethereum's signature curve (secp256k1), so signing is in software. We
tried the public-key engine for the light client's BLS maths; on our board its compute core
doesn't finish any job ([pke.md](pke.md)).

## The key store

**What the hardware does** (from the RTL). On every read from RRAM, the memory controller is told
which kind of reader is asking. Each storage slot can have an owner, and if the reader doesn't
match, the read returns zeros. The bootloader makes **process 3** the trusted reader and locks
that choice. Upstream, process 3 is Xous's keystore; in our image it's our signer.

**Where it stops:**

- It can't tell apart two programs of the same kind. There's one trusted process.
- Slots with no owner aren't checked, and ordinary app slots have none. Only boot code can set
  an owner.
- On a board in developer mode (every Dabao after its first self-built image), the bootloader
  erases owned slots on every boot.
- On A0 (our chip), the checks can be switched off by a register that has no lock. A1 keeps
  them on. On A0, what keeps that register safe is that only the signer can map it.

So our key sits in an open slot, protected by Xous's page ownership and the BIO fix below. The
signer runs as process 3 and is the only program that maps the slots
([xous-core-fork.md](xous-core-fork.md)).

**The way to a hardware-protected key.** The bootloader can generate **collateral** secrets
that belong to the trusted reader and survive developer mode, if boot1 carries its own keys.
Replacing that boot1 erases them. With our own boot1, the key would be derived from the
collateral: only process 3 could reach it, checked by the hardware, and reflashing boot1 would
destroy the key rather than reveal it. It's built and checked on the laptop. On our board, the
released boot0 (v0.10.0) erases the collateral whenever boot1 is developer-signed; a board with
the newer boot0 logic, which A1 boards are expected to carry, could run it.
Details: [custom-boot1.md](custom-boot1.md).

## BIO: an attack, proved and fixed

The BIO is four small extra processors for pin I/O. They can copy memory on their own (DMA),
which bypasses the MMU. The chip guards that path with a whitelist of allowed addresses
(from the RTL, `rtl/modules/bio_bdma/rtl/bio_bdma.sv`).

We found that Xous's BIO service let **any program set that whitelist to anything**. A test
program (`crates/bio-dma-probe`), using only public interfaces, loaded a four-instruction
program into a BIO core and read a storage slot and a page of RAM by physical address. Our fork
fixes it, and after the fix both reads fail. Details:
[xous-core-fork.md](xous-core-fork.md#3-the-bio-could-read-all-of-memory).

This is the hackathon's "attack it, then defend it", done through a software interface.

## Open RTL: checking the chip behaves as published

We read the RTL to answer questions the documentation didn't, then checked the answers on the
board:

| From the RTL | On the board |
|---|---|
| The hash engine's SHA3 mode is a raw Keccak permutation | Matches the official test vector; 200+ random inputs match software |
| The BIO's memory filter sends reads outside the whitelist to a harmless address | Reads with no window return zeros |
| Whitelisted pages are reachable | They read back exactly |
| Storage slots with no owner skip the access check, even for the BIO | An open slot was read through BIO DMA |

## Checking what software the board runs

- **Before the first flash** we ran the bootloader's read-only `audit` command
  (`scripts/board-audit.py`). Its hashes of both bootloaders matched Baochip's v0.10.0 release.
- **Our builds are reproducible.** The same commit gives byte-identical firmware, wherever it's
  built.
- **Reading a board back** needs a bootloader that supports it. `scripts/firmware-verify.py`
  compares a board's firmware with your own build using boot1's `peek` command, but the released
  boot1 doesn't include it. Our own boot1 adds firmware hashes to `audit`, so you could check
  that "this published commit, rebuilt by me, is exactly what's on this board".

## What we don't claim

- That we inspected the silicon itself (that needs IRIS).
- Hardware-accelerated signatures: only hashing uses the hardware.
- That the key is in hardware-protected storage today.
- That the chip is fully open: Baochip says some third-party blocks are closed.
