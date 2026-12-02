# The public-key engine: reverse-engineered, but it won't run on our board

The Baochip has a public-key engine (PKE) for big-number maths. We hoped it could speed up the
light client's BLS signature check. On our board, set up the way Xous sets up the chip, its
compute core never finishes a job. This page records what we learned, so the next person can
start from here. Nothing in the firmware uses the PKE.

Code: `crates/pke-bench` (a test image). Measured on our A0 board on 2026-11-28.

## What the chip's design says it does

Xous has the PKE's register map but no driver, and there's no documentation or test bench for
it. So everything here comes from reading its design (the RTL,
[baochip/baochip-1x](https://github.com/baochip/baochip-1x) at `tapeout-a0`,
`rtl/modules/crypto_top/rtl/pke.sv` and `rtl/modules/crypto_pke/`):

- It's a **fixed-function engine**, not a programmable one.
- It does **modular arithmetic over any prime up to 576 bits** (add, subtract, Montgomery
  multiply), plus **elliptic-curve point operations** (add, double, multiply), Ed25519, X25519,
  RSA, modular inverse and GCD.
- The BLS12-381 curve's 381-bit prime fits.

## Where it could have helped

The light client spends about 0.71 s per block header:

| Step | Time | Could the PKE do it? |
|---|---|---|
| add up ~494 public keys | 122 ms | yes: point additions on the curve |
| hash the message to the curve | 144 ms | no: needs a larger number system |
| unpack the signature | 52 ms | no |
| the pairing check | 390 ms | no |
| load a new committee (once every ~27 h) | 16.2 s | yes |

So the best case was about 0.1 s off each header, plus a faster committee load. Sending it
single multiplications would have lost to the cost of moving data over the bus.

## What happened on the board

| Job | Result |
|---|---|
| set up the BLS12-381 prime | hangs while computing a setup constant |
| GCD(12, 18), which needs no setup | hangs in its compute step |

In both cases the inputs load fine; the compute core just never finishes.

What we ruled out:

- **The clock.** We measured the PKE's own clock with the chip's frequency counter: it runs, at
  41 MHz.
- **The handover between clocks.** The start and done signals cross between clock domains in a
  way that works at any speed ratio.
- **The engine being switched off.** The bootloader switches on every crypto sub-engine, and
  the PKE's input side works.

The engine also has no soft reset, so after a hang each new attempt needs a chip reset.

## What would come next

We stopped because the payoff was small and every try cost a reset. The next step would be to
simulate the PKE's design (with Verilator) and see what the core is waiting for. Our guesses,
all untested: a memory or power setting for its own RAM, a register Xous never sets, or a clock
the design expects to be faster.

## Reproduce

```sh
SERVICE=pke-bench GENERIC_HID=0 scripts/build-device.sh dabao-console
scripts/flash-and-log.py --until "PKE DONE" vendor/xous-core/target/riscv32imac-unknown-xous-elf/release/{loader,xous,apps}.uf2
```

The probe runs a GCD first. If that ever completes, it goes on to work out the engine's data
layout and to time it against software, checking every result. It's a test image without the
signer, so flash the normal image again afterwards.
