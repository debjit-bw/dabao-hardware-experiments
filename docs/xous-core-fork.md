# What we changed in Xous, and why

The board runs [Xous](https://github.com/betrusted-io/xous-core), a small operating system
written in Rust. We build it from a fork: the `dabao-hackathon` branch of
[debjit-bw/xous-core](https://github.com/debjit-bw/xous-core/tree/dabao-hackathon), included
here as the `vendor/xous-core` submodule.

The fork is btchip's `devcon8-workshop` branch plus six commits. None of them changes the chip:
the hardware is exactly as Baochip shipped it. We changed only software that runs on it.

| Commit | What it does | In our firmware? |
|---|---|---|
| `36861b013` | Makes the image build work with Rust 1.100 | yes (build only) |
| `c8aeac994` | Lets a program reserve its key slots in the keystore | no longer: replaced by `ec255a6cf` |
| `b08da4ec9` | Stops programs from using the BIO to read other programs' memory | yes |
| `41d45d5a8`, `9adce6849` | Build tools for our own bootloader | no: built and checked, not installed ([custom-boot1.md](custom-boot1.md)) |
| `ec255a6cf` | Runs our signer as process 3, in place of the keystore | yes |

The board's bootloaders are Baochip's released v0.10.0, untouched.

## 1. The build fix

Rust 1.100 changed where Cargo puts build files, and the image builder looked in the old place
and stopped. We backported the fix upstream had already made (betrusted-io/xous-core#1023). It
doesn't affect security.

## 2. The keystore answered anyone

The chip has on-chip storage (RRAM) split into small slots. Programs don't read the slots
directly; they ask the **keystore**, a service that owns them all. But the keystore didn't
check who was asking. Any program, for example our USB parser after a bug, could ask for the
slots holding the signing key and get it.

The chip's hardware can't help here by itself. It does check reads against a slot's owner,
but it knows only a few kinds of reader, and it gives the trusted kind to a single program:
the keystore. Every read goes through the keystore, so to the hardware every read looks the
same.

Our first fix let a program reserve its slots in the keystore. It worked
([keystore-slot-claims.md](keystore-slot-claims.md)), but the better fix was to remove the
keystore altogether (section 4).

## 3. The BIO could read all of memory

The **BIO** is four tiny extra processors on the chip, meant for driving pins with precise
timing (LED strips, unusual serial protocols). They can also copy memory on their own (DMA).
That path doesn't go through the MMU, the hardware that keeps programs apart. The chip guards
it with a whitelist of allowed addresses instead.

The problem: Xous's BIO service let **any program set that whitelist to anything**. So any
program could whitelist all of memory, load a small program into a BIO core, and read whatever
it wanted.

We proved it on the board (2026-11-25) with a test program,
[`crates/bio-dma-probe`](../crates/bio-dma-probe), which used only public interfaces. It put a
test value in a storage slot and in a page of RAM, asked the BIO service to whitelist both, and
loaded a four-instruction program into a BIO core that reads an address and sends back what it
finds.

| | Before the fix | After the fix |
|---|---|---|
| A storage slot | read in full | not read (zeros) |
| A page of RAM, by physical address | read in full | not read (zeros) |
| BIO service log | | `BIO DMA windows refused ... only IFRAM is allowed` |

The test used its own slot, never the key's, but the same read works on any slot and on any
program's memory, including a key loaded into RAM for signing.

**The fix:** the BIO service now accepts a whitelist only if it covers the BIO's own memory
area (IFRAM). Otherwise it refuses and logs which program asked. Our firmware doesn't use the
BIO, so nothing is lost.

## 4. The signer becomes process 3

The bootloader tells the RRAM hardware that one program, **process 3**, is the trusted reader,
and then locks that setting. Normally process 3 is the keystore. We added a build option,
`--trusted-service`, that leaves the keystore out and puts **our signer** in its place.

The signer then does the job itself:

- At boot, it takes the storage slots, their access-control settings and the RRAM controller.
  Xous gives each physical page of memory to only one program, so once the signer has them,
  nothing else can.
- It refuses to run unless it's process 3.
- It keeps the verifier's own saved state (spending counters, light-client position), since
  those share a memory page with the key. It serves them only to the verifier, using a secret
  token that changes every boot. It never serves the key's slots.

We tested this on the board (2026-11-26) with [`crates/slot-probe`](../crates/slot-probe),
playing a compromised program:

| Attempt | Result |
|---|---|
| connect to the keystore | there isn't one |
| read or write the key's slots through the signer, without the token | refused |
| read or write the verifier's slots, without the token | refused |
| map the storage, its access settings or the RRAM controller | refused: already taken |

10 out of 10 as expected. On the normal image, the board kept its address, policy and spending
counter, and a Sepolia payment signed and landed.

What's still to come: the key sits in an "open" slot, which the hardware's owner check doesn't
cover. What keeps other programs out is Xous's page ownership. A truly hardware-protected key
needs our own bootloader: [custom-boot1.md](custom-boot1.md).

## Reproducing the tests

You need a board already flashed with this repo's firmware, the build setup from the
[README](../README.md#build-from-source), and the flasher:

```sh
python3 -m venv .venv-flash
.venv-flash/bin/pip install pyserial progressbar2
export PYTHON="$PWD/.venv-flash/bin/python"
T=riscv32imac-unknown-xous-elf
R=vendor/xous-core/target/$T/release
```

Press reset when the flash script says `waiting ... for boot1`. Test images can't sign
anything, so flash the normal image afterwards.

**The signer as process 3:**

```sh
cargo build --release -p slot-probe --target $T --features board-dabao,bao1x
GENERIC_HID=0 scripts/build-device.sh target/$T/release/slot-probe
scripts/flash-and-log.py --log-secs 120 $R/loader.uf2 $R/xous.uf2 $R/apps.uf2
```

Expect `PROBE summary: 10/10 as expected`.

**The BIO fix.** This probe needs the keystore to plant its test value, so check out this repo
at `5181823` first (the last version with the keystore):

```sh
cargo build --release -p bio-dma-probe --target $T --features board-dabao,bao1x
GENERIC_HID=0 scripts/build-device.sh target/$T/release/bio-dma-probe
scripts/flash-and-log.py --log-secs 120 $R/xous.uf2 $R/apps.uf2
```

Expect `PROBE summary: RRAM slot blocked / SRAM blocked`. To see the hole, build once with the
stock BIO service, then put the fixed one back:

```sh
git -C vendor/xous-core checkout c8aeac994 -- services/bao1x-hal-service/src/servers/bio.rs
GENERIC_HID=0 scripts/build-device.sh target/$T/release/bio-dma-probe
git -C vendor/xous-core checkout HEAD -- services/bao1x-hal-service/src/servers/bio.rs
scripts/flash-and-log.py --log-secs 120 $R/xous.uf2 $R/apps.uf2
```

Expect `PROBE summary: RRAM slot READ / SRAM READ`.

**Back to the normal image:**

```sh
scripts/build-device.sh
scripts/flash-and-log.py --log-secs 20 $R/loader.uf2 $R/xous.uf2 $R/apps.uf2
target/debug/dabao-host address
target/debug/dabao-host policy
```

Check the address and policy before signing anything.

## Upstream

The build fix is already upstream (#1023; the backport for btchip's branch is
btchip/xous-core#1). The other changes haven't been sent upstream yet.
