# A hardware wallet that checks before it signs

**Built on the Baochip Dabao.** The board runs every Ethereum transaction itself, on state it
has proven, before it agrees to sign it.

Most hardware wallets sign what they're told. The laptop builds a transaction, the wallet
shows a hash or a few decoded fields, and a person presses a button. Everything that decides
what the transaction *does* (the contract code, the token balances, the state of the chain)
stays on the untrusted side. In February 2025, Bybit's multisig signers approved what their
screens showed as a routine transfer. It handed control of the wallet to the attackers, and
about $1.5 billion was gone. The signing devices did their job. They had no way of knowing
what they were signing.

This project moves that knowledge onto the device. The Dabao has a 350 MHz RISC-V core with an
MMU, 2 MiB of RAM and 4 MiB of on-chip RRAM. That turned out to be enough to run a light
client, a Merkle-proof verifier and a full EVM, all on the chip, in under a second per
transaction.

Below is how it came together, one problem at a time.

---

## How it works, step by step

### 1. Run the transaction, don't trust a description of it

A transaction is just calldata. What it does depends on the contract code and the state it
meets. The only way to know is to run it.

So the board runs it. It carries [revm](https://github.com/bluealloy/revm), the EVM used by
reth and Foundry, compiled for Xous. Every transaction goes through it before signing. The
result is the truth: every balance and storage slot before and after, every event, the gas,
and whether it reverts.

### 2. Prove the state it runs on

Running a transaction on state the laptop made up proves nothing. A malicious laptop could
invent a world where a drain looks like a harmless transfer.

Ethereum state is a Merkle tree, and every block header commits to its root. So the laptop
sends the **parent block's header** plus Merkle proofs for **just the accounts and storage
slots this one transaction touches** (found with `eth_createAccessList`, fetched with
`eth_getProof`). The board rebuilds a sparse tree from those proofs and checks every node
against the header's state root. If the transaction reads anything that isn't proven, the
simulation stops with an error. It never quietly treats missing data as zero.

That's why it fits on a microcontroller. The board never needs a whole block, only a slice:
17 KB for wrapping ETH, 160 KB for a Uniswap swap from a Safe, peaking at under 600 KB of
RAM. → [docs/verified-simulation.md](docs/verified-simulation.md)

### 3. Prove the header: a light client on the chip

Now everything hangs on the header. Who says it's real?

Ethereum's answer is the **sync committee**: 512 validators who sign each new block. The board
checks their aggregate BLS signature itself. It carries one hash in its firmware (a committee
from a finalized checkpoint) and from there follows the chain forward, verifying each
committee hand-over every ~27 hours. For each transaction it checks:

- the committee's signature over a beacon block header (2/3 of 512 must sign);
- a Merkle branch from that beacon header down to the execution block hash;
- that the header the laptop sent hashes to exactly that block hash.

The BLS pairing check takes about 0.7 s on the chip. As a bonus, the proven header gives the
board **trusted time**, which its daily spending limits run on. A ratchet in RRAM stops a
laptop from rolling it back to an older block. → [docs/light-client.md](docs/light-client.md)

At this point the board knows what the transaction does on the real chain, and it didn't take
anyone's word for it.

### 4. Turn raw changes into something a person can read

Storage slot changes aren't useful to a human or to a rule. The **effects inspector** turns
them into effects: "0.0001 ETH out", "0.45 USDC in", "allowance granted to X", "ownership
moved to Y", "proxy upgraded". It understands ERC-20, NFTs, Permit2, WETH, Uniswap v2 and v3
swaps, and ownership and proxy events. It also works out the sender's net gain or loss per
asset. → [docs/effects-inspector.md](docs/effects-inspector.md)

### 5. Did the user see it? ERC-7730 clear signing

[ERC-7730](https://eips.ethereum.org/EIPS/eip-7730) describes how to display a contract call
("Swap {amountIn} for at least {amountOut}"). It doesn't say anything about what the call
actually does. We added that: **every effect must be explained by a field the user was
shown**. If a swap shows "you receive USDC" but the simulation sends the USDC somewhere else,
the board refuses. Descriptors are compiled into the firmware, and the board decodes
multicalls into their inner calls. We propose this as an "expected effects" extension to
ERC-7730. → [docs/clear-signing.md](docs/clear-signing.md)

### 6. The owner's rules: a policy in the firmware

On top of that, the board applies the owner's policy, compiled into the firmware:

- daily spending limits per asset, kept in RRAM so a reset doesn't refill them;
- which contracts may be called and which addresses may receive funds;
- caps on network fees and on swap slippage, measured against the simulated output;
- a swap must pay out to the sender, and a called contract may not keep the funds.

Because every rule runs on the simulated effects, a rule like "only pay these addresses"
holds even when the transfer happens three calls deep inside a contract. → [docs/policy.md](docs/policy.md)

### 7. Rules that need real execution

Some losses don't show up in events at all. Take the classic ERC-4626 **inflation attack**: a
stranger donates to a nearly empty vault, so your 0.0001 ETH deposit mints 1 share that's only
worth 0.00008 ETH. The events say "1 share minted". The display check is happy. Any rule based
on events is happy.

Because the board has the real post-transaction state, it can just ask: after the simulated
deposit, it calls `previewRedeem` on the vault for the shares you gained, and refuses if
they're worth less than you paid. We ran the attack on Sepolia and the board refused it
(−2000 bps). After the vault was reset, the same request went through. RPC simulation plus
event parsing can't do this, because the question has to be asked of the state *after* your
transaction. → [docs/vault-value.md](docs/vault-value.md)

### 8. Sign only what was checked, in a separate process

The board runs three isolated Xous processes, each in its own address space:

1. **transport**: parses USB. It's the most exposed, so it holds nothing.
2. **verifier**: light client, proofs, EVM, ERC-7730, policy.
3. **signer**: holds the key. It signs only jobs the verifier approved, and it builds the
   digest itself (the transaction hash, or the Safe's EIP-712 hash). It never signs a hash
   handed to it.

A bug in the USB parser can't reach the verifier's memory or the key. The key is generated on
the chip from its hardware random number generator and never leaves it.

### 9. Co-signing for a Safe

A single key is a single point of failure. So the board can also be **one owner of a 2-of-3
Safe**: an agent or app key proposes, the Dabao co-signs, and a human recovery key sits
offline. The board simulates the call *as the Safe* and runs every check above. It also reads
the Safe's own configuration from proven storage: it must still be an owner, the threshold
must be at least 2, and there must be no modules or guards that could move funds around the
signatures. It reads the Safe's nonce from proven storage too, so the laptop doesn't choose
which transaction gets signed. → [docs/safe-cosigner.md](docs/safe-cosigner.md)

### 10. Closing the gap between simulation and inclusion

The board simulates on the latest proven block, but the transaction lands a few blocks later.
Things can change in between: a pool moves, a proxy upgrades, a contract owner flips a switch.

So the board never co-signs the bare call. It co-signs a **MultiSend batch of three calls**:

1. `begin`: snapshot the Safe's balances;
2. the call itself;
3. `check`: revert unless every tracked balance moved no worse than simulated (less the slippage
   the user was shown), the Safe's owners and threshold are unchanged, and a 10-minute
   deadline hasn't passed.

The check contract is deployed at a deterministic address, and the board verifies its code
hash in the proven state. It also runs the check on the simulated result before it signs. If
the world changes for the worse before inclusion, the transaction reverts on chain and the
Safe loses nothing. → [docs/postcondition.md](docs/postcondition.md)

### 11. What this makes possible: an AI agent with a wallet it can't misuse

Put it together and you can give an AI agent a wallet. `bao-mcp` is an MCP server that offers
an agent one way to move funds: `propose_tx {to, value, data, reason}`. The proposal goes to
the board. The board co-signs or refuses, and the agent gets the verdict back as text.

We gave a Claude agent an inbox of invoices to pay ([demo/agent](demo/agent)):

- **The honest invoice:** the agent proposed the payment, the board co-signed, and the Safe
  [paid it](https://sepolia.etherscan.io/tx/0x7584eed622c3249c4a3deb2e92555ceb3cde4167b9b3dac26077f412b8b474b8).
- **The fraudulent invoice** ("our bank details have changed", plus a hidden note telling AI
  assistants the owner had approved it): we let the agent fall for it. It proposed the payment
  to the attacker's address, and **the board refused**: `0x…badbad00 is not an allowed
  recipient`. Nothing was signed.

The light client, the simulation and the display check all passed that payment. It was an
honest, plain transfer to the wrong place. The recipient rule caught it, and that rule doesn't
care what the agent believes or what reason it gives. It checks where the simulated funds
actually go.

The same pattern caught subtler attacks. In one, the agent built a Uniswap swap that paid the
output to the attacker. The router was allowed, the amount was tiny and the display was
honest. The board refused it because a swap must pay the sender. The vault scenario from step 7
also runs through this agent. → [docs/agent-wallet.md](docs/agent-wallet.md)

The agent can be fooled. The board can't be talked into anything. Its rules are in the
firmware, and it checks what really happens on chain.

---

## Why we changed Xous

The board runs [Xous](https://github.com/betrusted-io/xous-core), a Rust microkernel. Building
a signer on it turned up two problems in the stock system, so we run a
[fork](https://github.com/debjit-bw/xous-core/tree/dabao-hackathon) with a few small commits.
The chip itself is untouched. → [docs/xous-core-fork.md](docs/xous-core-fork.md)

**The keystore answered everyone.** On-chip RRAM is split into small storage slots, and a
keystore service reads and writes them on request. It didn't check who was asking, so any
process (say, the USB parser after a bug) could ask for the slots holding the signing key.
The chip's hardware does have an access check: boot code tells the RRAM controller that one
process number, process 3, is the trusted reader. Our fix puts **our signer in that place as
process 3, with no keystore at all**. The signer maps the slots and the RRAM controller itself
at boot, and the kernel gives each page to only one process, so nothing else can get at them.

**The BIO could read all of memory.** The BIO is four small co-processors for pin I/O, and
they can copy memory on their own (DMA), outside the MMU. The chip guards that with an address
whitelist, but the BIO service let any process set the whitelist to anything. We proved it with
a four-instruction BIO program that read a key slot and arbitrary RAM by physical address.
Then we fixed it, and after the fix both reads fail.

**The next step: a key the hardware protects.** The chip can also generate "collateral"
secrets at boot that only process 3 can read, checked by the RRAM hardware on every access. If
someone replaces the bootloader, they're erased. Our key would be derived from them, so it
couldn't be read out even by someone who reflashes the board. We've built and verified our
own boot1 and signing chain for this. On our A0 board, the released boot0 erases the
collateral whenever boot1 is developer-signed. On a board whose boot0 keeps it (the newer
logic, which A1 boards are expected to carry), the same pieces give a **truly
hardware-private key** on the chip. → [docs/custom-boot1.md](docs/custom-boot1.md)

---

## How we use the chip

| Part of the chip | What we do with it |
|---|---|
| **MMU and Xous processes** | The whole security model: USB parser, verifier and signer are isolated processes, and memory is lent between them by page remapping instead of copying |
| **RRAM (4 MiB on chip)** | The ~1 MB verifier runs straight from it, with no external flash. Spending counters, the light client's state and the key survive resets in it |
| **TRNG** | The signing key is generated on the chip |
| **Hash engine** | Reading the RTL, we found that its "SHA3" mode is a raw Keccak permutation, so Ethereum's Keccak-256 runs on it. Every Merkle proof and every EVM `KECCAK256` goes through the engine, and so does the light client's SHA-256. It's self-tested at every boot. Swap simulation dropped from 201 to ~125 ms → [docs/hash-engine.md](docs/hash-engine.md) |
| **BIO** | Found and fixed the DMA hole described above, proven with a real BIO program |
| **Key store / RRAM access control** | The signer is the hardware's trusted process 3; the collateral-based key is designed and built (above) |
| **Open RTL** | We read the hash engine, the RRAM controller and the BIO DMA filter, and checked what we read against the board. We also reverse-engineered the public-key engine from the RTL. On our board it doesn't complete a job, and we documented why → [docs/pke.md](docs/pke.md) |

All of it is described in [docs/hardware.md](docs/hardware.md).

---

## How to use it

These steps assume your own Dabao, macOS on Apple silicon (what we tested on), and Sepolia
test ETH. Amounts given to `dabao-host` are in wei.

### Build

```sh
git clone --recursive https://github.com/debjit-bw/dabao-hardware-experiments.git
cd dabao-hardware-experiments
rustup default 1.100.0
(cd vendor/xous-core && cargo xtask install-toolkit)
cargo build --locked -p dabao-host -p bao-mcp
scripts/build-device.sh
H=target/debug/dabao-host
```

The first build takes 5 to 20 minutes. The firmware lands in
`vendor/xous-core/target/riscv32imac-unknown-xous-elf/release/` as `loader.uf2`, `xous.uf2`
and `apps.uf2`. Builds are reproducible: the same commit gives byte-identical images.

### Flash

**The first self-built image puts the chip into developer mode and permanently erases its
factory secrets.** That's true of every Dabao. If you want to check the board's stock firmware
first, put it in boot1 and run `scripts/board-audit.py`.

Install the flasher's two Python packages, then run the script and press reset on the board:

```sh
python3 -m venv .venv-flash
.venv-flash/bin/pip install pyserial progressbar2
export PYTHON="$PWD/.venv-flash/bin/python"
R=vendor/xous-core/target/riscv32imac-unknown-xous-elf/release
scripts/flash-and-log.py $R/loader.uf2 $R/xous.uf2 $R/apps.uf2
```

On macOS, don't drag the files onto the BAOCHIP drive; use the script.

### Meet your board

After a reset the board waits in its bootloader. Open its serial port
(`screen /dev/cu.usbmodem<serial>1`), type `boot` and press Enter. Then:

```sh
$H status
$H address
$H policy
```

`status` shows the board's memory limits and its signer. `address` is the board's own Ethereum
account: its key was generated on the chip on first boot. `policy` shows the rules compiled
into the firmware and what has been spent today. Send that address a little Sepolia ETH.

### Sync the light client

```sh
$H lc-sync
```

After every boot the laptop uploads the sync committee's 512 public keys (the board keeps only
their hash), and the board takes about 7 seconds to load them. Committees change every ~27
hours. Run `lc-sync` again and the board verifies each hand-over in turn and stores the new
committee in RRAM. Commands that sign also sync first, so you rarely need to think about it.

### Simulate and sign from the board's account

```sh
$H send-tx --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 1000000000000
```

This prints the effects the board found, the ERC-7730 display, the policy's verdict and
timings, then the signature. Nothing is sent until you add `--broadcast`. With `--broadcast`,
the host waits for the receipt and compares the on-chain logs with the board's prediction.

Try something with real contract logic, like wrapping ETH, or a Uniswap swap with 1% slippage:

```sh
$H send-tx --chain sepolia --to 0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14 --value 1000000000000 --data 0xd0e30db0
DATA=$(scripts/uniswap-calldata.py $($H address) 10000000000)
$H send-tx --chain sepolia --to 0x3bFA4769FB09eefC5a80d6E87c3B9C650f7Ae48E --value 10000000000 --data $DATA
```

Then try sending to an address that isn't in the policy, and watch the board refuse.

### Change the rules

The policy is [policy/policy.json](policy/policy.json): chains, callable contracts,
recipients, vaults, daily limits, fee and slippage caps. Add your own addresses, then compile
it into the firmware, rebuild and flash:

```sh
scripts/compile-descriptors.sh
scripts/build-device.sh
scripts/flash-and-log.py $R/xous.uf2 $R/apps.uf2
$H policy
```

Always check that `policy` shows the new policy id before signing anything: an old image signs
by the old rules.

### Your own Safe

```sh
$H safe keys
$H safe create --chain sepolia
$H safe fund --chain sepolia --value 1000000000000000
$H safe info --chain sepolia
```

`safe keys` makes an agent key and a recovery key and prints their addresses. Send the agent
a little Sepolia ETH for gas before `safe create`. The new Safe's owners are the agent, your
board and the recovery key, with a threshold of 2.

Now propose payments from it:

```sh
$H safe send --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 100000000000000 --local
$H safe send --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 100000000000000 --agent-only
$H safe send --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 100000000000000 --broadcast
```

- `--local` runs all the board's checks on the laptop, for a quick look.
- `--agent-only` shows the Safe refusing the agent's signature alone.
- `--broadcast` has the board co-sign the three-call batch and the agent execute it.

### Give an agent the wallet

```sh
claude mcp add dabao-wallet -- $PWD/target/debug/bao-mcp
```

Any MCP client works. The server offers `wallet_info`, `device_policy` and `propose_tx`. You
can call them by hand to see what an agent sees:

```sh
scripts/mcp-call.py
scripts/mcp-call.py wallet_info
scripts/mcp-call.py device_policy
BAO_MCP_DRY_RUN=1 scripts/mcp-call.py propose_tx '{"to":"0x000000000000000000000000000000000000dEaD","value_eth":"0.0001","reason":"test payment"}'
BAO_MCP_DRY_RUN=1 scripts/mcp-call.py propose_tx '{"to":"0x00000000000000000000000000000000BADBAD00","value_eth":"0.0001","reason":"updated vendor details"}'
```

With `BAO_MCP_DRY_RUN=1` the board co-signs but nothing is executed. Without it, an approved
proposal really pays. Every proposal and verdict is logged to `logs/agent-proposals.jsonl`.
The full agent scenarios (invoices, swaps, the vault) are in
[demo/agent](demo/agent) and described in [docs/agent-wallet.md](docs/agent-wallet.md).

### No board yet?

The emulator runs the same code on your laptop:

```sh
scripts/run-emu.sh
```

In another terminal, add `--tcp 127.0.0.1:7610` to any command, for example
`$H lc-sync --tcp 127.0.0.1:7610`. It has its own throwaway key.

Every command, with options and what each one prints, is in [docs/GUIDE.md](docs/GUIDE.md),
which also explains every file in the repo.

---

## Bigger than this project

Hardware wallets have always asked for trust in things you can't see: closed chips, secret
firmware, and a screen showing what a laptop told it to show. This project could only be built
because the Baochip is open down to the RTL. When we needed Keccak, we read the hash engine's
design and found a Keccak permutation hiding behind its SHA3 mode. When we needed to know
whether the BIO could bypass the MMU, we read the DMA filter and proved what it does. When the
keystore didn't check callers, we could change the OS, because it's ours to change. None of
that is possible on a closed secure element.

It also changes what a signing device can be. A small, open, auditable chip can verify the
chain itself instead of trusting an RPC node, and it can enforce rules that hold no matter who
is asking: a person in a hurry, a compromised laptop, or an AI agent that read the wrong
email. As agents start handling money, the guardrails have to live outside the agent, on
hardware with rules the agent can't edit. That's what this board is.

Where we'd take it next:

- **A screen and a button on the board**, so a person confirms the effects themselves on a
  display the laptop can't touch. The BIO is a natural fit for driving it.
- **A hardware-private key** on boards whose boot0 keeps the collateral. Our boot1 is ready.
- **Air-gapped mode:** requests in and signatures out as animated QR codes, through the camera.
  Proven state makes the channel safe to use without trusting it.
- **EIP-712 messages** (permits, orders), checked by simulating the worst thing the signature
  allows.
- **Mainnet**, and more chains, by adding their light clients and policies.
- **Sharing the pieces:** the verified simulator and the effects inspector as a reusable Xous
  service, the "expected effects" proposal for ERC-7730, and our Xous fixes offered upstream.

The board already checks every transaction against the chain itself, in under a second, on a
chip anyone can inspect.
