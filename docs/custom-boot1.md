# Our own bootloader, for a key the hardware protects

**Status:** built and checked on a laptop, not installed. It needs a board whose first-stage
bootloader (boot0) keeps the chip's "collateral" secrets when boot1 is developer-signed. Ours,
the released v0.10.0, doesn't (details below). Background:
[hardware.md](hardware.md#the-key-store).

## Why

Today the signing key sits in an "open" storage slot. Xous's page ownership keeps other
programs out, but the hardware itself doesn't check who reads it, and someone who reflashes
the board can read it.

The chip has a feature for exactly this: **collateral** secrets. The second-stage bootloader
(boot1) generates them on the chip from its random number generator. Only process 3 can read
them, checked by the RRAM hardware on every read, and they survive developer mode. But they're
kept only when boot1 carries a third party's own keys. With the stock boot1, boot0 erases them
on every boot.

With our own boot1:

1. **The key never exists outside the chip.** It's derived from the collateral, so it can't be
   read out, not even by us.
2. **Only firmware signed with our key runs.** Today any developer-signed firmware does.
3. **Replacing the bootloader destroys the key.** Installing a boot1 with different keys makes
   boot0 erase the collateral first, so the key is gone rather than stolen.

## Why it can't run on our board

The chip boots in two stages: boot0, which we never change, then boot1. Our boot0 is the
released v0.10.0, and that version erases the collateral whenever boot1 is signed with the
developer key, to close a loophole.

Upstream later removed that rule (commit `012ace556`), after closing the same loophole another
way. But only Baochip holds the keys for a non-developer boot1, so any boot1 we make is
developer-signed, and on our boot0 the collateral is erased at every boot.

On a board whose boot0 has the newer logic, which A1 boards are expected to carry, the same
pieces give a truly hardware-private key. We don't yet know which boot0 production A1 boards
ship with.

Two more things differ on our A0 chip:

- **Its recovery image can rewrite boot0.** Upstream builds it that way by default on A0. Ours is
  built without that feature, and we checked that the image contains no boot0-writing code.
- **The RRAM hardware check can be switched off on A0** by a register with no lock (A1 keeps it
  on permanently). On A0, "only process 3 can read the collateral" therefore also relies on no
  other program being able to reach that register. The signer holds it, as described in
  [xous-core-fork.md](xous-core-fork.md).

## What we built

All of it is in our fork and builds on the laptop:

1. **Signing tool:** puts our public key in all four of boot1's key slots and counter-signs it.
   Upstream fills the spare slots with random keys, so every build differs. Ours gives the
   same boot1 bytes on every build. (Empty slots would have been dangerous: an all-zero key
   would let boot0 accept forged signatures.)
2. **Build:** `cargo xtask bao1x-boot1 --thirdparty` turns on boot1's collateral generation.
3. **Firmware signing:** `FIRMWARE_KEY=.dabao-firmware-key/firmware.key scripts/build-device.sh`
   signs the firmware with our key. Checked: it verifies with our key and not with the developer
   key. Never flash these images on a board with the stock boot1, which refuses them.
4. **Firmware hashes in `audit`:** the stock boot1's `audit` command hashes only the
   bootloaders. Ours also prints the hash of each firmware image. Since our builds are
   reproducible, anyone could check that a board runs exactly the firmware a given commit
   builds to. `scripts/firmware-verify.py --hashes` prints the expected values.
5. **The signer as process 3:** done and running on the board
   ([xous-core-fork.md](xous-core-fork.md)). The last step would derive the key from the
   collateral (HKDF-SHA256 over the three collateral slots, salted with the chip's ID).

## What installing it would change for good

The chip has a few one-way counters that can only go up. Installing our boot1 moves some of
them, for example to record a bootloader update in progress. None of these changes is harmful
if the new boot1 starts. It also sets "third-party mode" permanently, which `audit` then
reports.

## Risks

- **Bricking.** If boot1 is bad, boot0 falls back to the recovery image in the loader area. If
  that's bad too, the board has nothing to run. Rule: never write boot1 without a working
  recovery image in place.
- **A boot1 that starts but refuses our firmware**, for example after a signing mistake. The
  recovery image can put back a known-good boot1 over USB.
- **Losing the collateral loses the key**, and everything at its address. That's the point of
  the design. On the Safe it's survivable: the other two owners swap the board out.
- **The firmware signing key becomes the most valuable secret.** Whoever holds it can run code
  as process 3. It must not live on the laptop that talks to the board.

## Steps

1. Build and check everything on the laptop. **Done** (2026-11-26).
2. Make the signer process 3 on the current boot chain. **Done and running** (2026-11-26).
3. Install our boot1 with the recovery image in place; check that the collateral survives
   reboots and developer-signed firmware is refused. **Needs a board with the newer boot0.**
4. Derive the key from the collateral. This gives a new address, so first move the Safe's
   owner over and move the board account's ETH.
