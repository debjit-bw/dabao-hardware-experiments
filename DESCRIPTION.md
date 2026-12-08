# Trust Issues: A hardware wallet that checks before it signs

**Built on the Baochip.** Before this board signs an Ethereum transaction, it runs the
transaction itself, on chain state it has checked itself, and looks at what would actually
happen.

The project site, with animated diagrams of how it works: **[dabao.debjit.dev](https://dabao.debjit.dev/)**.

A typical hardware wallet keeps your key safe, but it doesn't know much about what it's
signing. Your laptop builds the transaction. The wallet shows you a hash, or a few decoded
fields, and you press a button. The things that decide what the transaction will really do
(the contract's code, the balances, the current state of the chain) are all on the laptop
side, and the wallet takes the laptop's word for them.

This has gone badly wrong before. In February 2025 the exchange Bybit lost nearly $1.5 billion
in ETH from its multisig cold wallet. Its signers thought they were approving a routine
transfer, and that's what their screens showed. The app they used had been tampered with, and
what they actually signed handed control of the wallet to the attackers. Their hardware
wallets signed it, because they had no way to tell what it would do.

So we asked: could the signing device find out for itself? The Dabao has a 350 MHz RISC-V
processor with an MMU, 2 MiB of RAM and 4 MiB of on-chip storage (RRAM). It turns out that's
enough to run an Ethereum light client, check Merkle proofs and run a full EVM on the chip, in
under a second per transaction.

Here's how it fits together. Each step fixes a gap the previous one leaves.

---

## How it works, step by step

### 1. Run the transaction

A transaction is mostly calldata: "call this function with these arguments". What it does
depends on the code it reaches and the state that code reads. A short description can't tell
you that reliably. Running it can.

So the board carries [revm](https://github.com/bluealloy/revm), the Rust EVM used by reth and
Foundry, compiled for Xous, the operating system on the chip. Every transaction runs through it
before signing. Afterwards the board knows whether it succeeds, how much gas it uses, which
events it emits, and every balance and storage value it changes.

### 2. Check the state it runs on

Running a transaction only helps if the state is real. A hacked laptop could invent a world in
which draining your wallet looks like a small payment.

Ethereum makes this checkable. All of its state sits in a Merkle tree, and every block header
contains the tree's root hash. So the laptop sends the board two things:

- the header of the latest block, about 600 bytes;
- Merkle proofs for only the accounts and storage slots this transaction touches. The laptop
  finds them with `eth_createAccessList` and fetches them with `eth_getProof`.

The board checks every proof against the root in the header. If the transaction tries to read
something that wasn't proven, the simulation stops with an error. It never guesses, and it never
quietly reads a missing value as zero.

This is also why it fits on a small chip: the board never sees a whole block, only the slice
of state one transaction needs. A wrap of ETH needs about 17 KB; a Uniswap swap from a Safe
about 160 KB, and that's the heaviest case, peaking just under 600 KB of RAM. More in
[docs/verified-simulation.md](docs/verified-simulation.md).

### 3. Check the header with a light client

Now everything depends on that block header being real, so the board checks it too.

Ethereum has a way to do this without downloading the chain. A group of 512 validators, the
**sync committee**, signs each new block. Their signatures combine into one BLS signature that
the board can check. A new committee takes over about every 27 hours, and the old one signs the
hand-over.

The firmware contains a single hash: the fingerprint of one committee we took from a finalized
checkpoint. From there the board follows the hand-overs forward, saving its position in RRAM.
For each transaction it checks that:

- at least two-thirds of the committee signed a beacon block;
- a short Merkle branch links that beacon block to the execution block's hash;
- the header the laptop sent hashes to exactly that block hash.

The signature check takes about 0.7 seconds on the chip. The board has no clock of its own, so
a checked header also tells it roughly what time it is: the block's timestamp is genuine, though
a laptop could show it an older block than the latest. Its daily spending limits run on that
time. Because it can only lag behind, the worst a laptop can do is make the budget refill late.
Three things keep the lag small:

- the board refuses any block older than the last one it signed on, even after a reboot;
- it also counts the seconds since it last saw a fresh block, and knows a new slot comes every
  12 seconds. So while it stays powered, a block more than 5 minutes behind where the chain must
  now be is refused;
- for a Safe, the final on-chain check (step 10) expires 10 minutes after the block's
  timestamp, so a transaction simulated on an old block simply reverts. More in
[docs/light-client.md](docs/light-client.md).

With steps 1 to 3 together, the board knows what the transaction does on the real chain,
without relying on the laptop or an RPC node.

### 4. Turn the raw result into effects

A list of changed storage slots is hard for a person or a rule to use. The **effects inspector**
turns it into plain statements: "0.0001 ETH sent to X", "0.45 USDC received", "allowance given
to Y", "owner changed", "proxy upgraded". It knows ERC-20 tokens, NFTs, Permit2, WETH, Uniswap
v2 and v3 swaps, and ownership and proxy events. It also adds up what the sender gains or loses
in each asset. More in [docs/effects-inspector.md](docs/effects-inspector.md).

### 5. Check the effects against what the user is shown

[ERC-7730](https://eips.ethereum.org/EIPS/eip-7730) is a standard way to describe how a contract
call should be displayed, like "Swap {amountIn} for at least {amountOut}". It covers the
display, but not whether the call actually does what the display says.

We added that check. **Every effect must be explained by a field the user would see.** If the
screen says "you receive USDC" but the simulation sends the USDC to someone else, the board
refuses. The descriptors are built into the firmware, and multicalls are unpacked into their
inner calls. We'd like to propose this to ERC-7730 as an "expected effects" extension. More in
[docs/clear-signing.md](docs/clear-signing.md).

### 6. The owner's rules

On top of that, the board applies a policy that's compiled into its firmware:

- daily spending limits per asset, stored in RRAM so a reset doesn't refill them;
- which contracts may be called and which addresses may receive funds;
- caps on network fees, and on swap slippage measured against the simulated result;
- a swap must pay out to the sender, and a contract you call may not keep your funds.

Because the rules look at simulated effects rather than calldata, "only pay these addresses"
still holds when the payment happens three calls deep inside some contract. More in
[docs/policy.md](docs/policy.md).

### 7. Ask the chain after the transaction

Some losses don't show up in any event. A good example is the ERC-4626 **inflation attack**. A
stranger donates to a nearly empty vault, and your 0.0001 ETH deposit then mints 1 share
that's only worth 0.00008 ETH. The events just say "1 share minted", which looks fine to the
display check and to any rule based on events.

The board has the state as it would be after your transaction, so it can ask the vault
directly. After the simulated deposit, it calls `previewRedeem` for the shares you received,
and refuses if they're worth noticeably less than you paid. We ran the attack on Sepolia and
the board refused the deposit (a 20% loss). Once the vault was reset, the same deposit went
through. An RPC simulation that only reads events can't do this; the question has to be asked
of the state your transaction leaves behind. More in [docs/vault-value.md](docs/vault-value.md).

### 8. Keep the key in its own process

The board runs three separate Xous processes, and the MMU keeps each one's memory private:

1. **transport** reads USB messages from the laptop. It's the part an attacker can reach most
   easily, so it holds nothing worth stealing.
2. **verifier** does all the checking from steps 2 to 7.
3. **signer** holds the key. It signs only jobs the verifier approved, and it computes the hash
   to sign itself (the transaction hash, or the Safe's EIP-712 hash). Nobody can hand it a hash.

A bug in the USB code can't reach the verifier's memory or the key. The key is generated on the
chip, from its hardware random number generator, and never leaves it.

### 9. Co-sign for a Safe

One key is still one point of failure, so the board can also be **one of three owners of a
Safe** that needs two signatures. An agent or an app key proposes a transaction, the Dabao
co-signs it, and a recovery key is kept offline.

The board simulates the call as the Safe and runs all the checks above. It also reads the
Safe's own settings from proven storage: it must still be an owner, at least two signatures must
still be needed, and there must be no modules or guards that could move funds without the
owners. The Safe's nonce comes from proven storage too, so the laptop can't pick which
transaction gets signed. More in [docs/safe-cosigner.md](docs/safe-cosigner.md).

### 10. Cover the time before it lands

The board simulates on the latest proven block, but the transaction gets included a few blocks
later. In between, a pool price can move, a contract can be upgraded, or an owner can flip a
setting.

So the board doesn't co-sign the call on its own. It co-signs a **batch of three calls**
(through Safe's MultiSend):

1. `begin` records the Safe's balances;
2. the call itself runs;
3. `check` reverts the whole batch unless every balance moved no worse than the simulation said
   (less the slippage the user agreed to), the Safe's owners and threshold are unchanged, and
   no more than 10 minutes have passed.

The check contract lives at a fixed address, and the board confirms its code in the proven
state before trusting it. It also runs the check on the simulated result before signing. If
things change for the worse before inclusion, the transaction reverts and the Safe keeps its
funds. More in [docs/postcondition.md](docs/postcondition.md).

### 11. Give an AI agent a wallet

All of this makes it reasonable to let an AI agent spend money. `bao-mcp` is an MCP server
that gives an agent one way to move funds: `propose_tx {to, value, data, reason}`. The proposal
goes to the board, the board co-signs or refuses, and the agent gets the answer back as text.

We tried it with a Claude agent and an inbox of invoices to pay ([demo/agent](demo/agent)):

- **A real invoice:** the agent proposed the payment, the board co-signed, and the Safe
  [paid it](https://sepolia.etherscan.io/tx/0x7584eed622c3249c4a3deb2e92555ceb3cde4167b9b3dac26077f412b8b474b8).
- **A fake invoice** saying "our bank details have changed", with a hidden note telling AI
  assistants the owner had already approved it. We let the agent believe it, and it proposed
  paying the attacker. The board refused: `0x…badbad00 is not an allowed recipient`. Nothing was
  signed.

That fake payment passed the light client, the simulation and the display check, because it
was an honest, ordinary transfer, just to the wrong person. The recipient rule stopped it. That
rule doesn't care what the agent believes or what reason it gives, only where the simulated
funds end up.

The same setup caught a sneakier version: a Uniswap swap whose output went to the attacker.
The router was allowed, the amount was tiny and the display was accurate, but the board
refused because a swap has to pay the sender. The vault attack from step 7 also runs through
the agent. More in [docs/agent-wallet.md](docs/agent-wallet.md).

So an agent can still be tricked, but the board decides what gets signed, using rules in its
firmware and the real outcome on chain.

---

## Why we changed Xous

The board runs [Xous](https://github.com/betrusted-io/xous-core), a microkernel written in
Rust. While building the signer we found two problems in the stock system, so we run a
[fork](https://github.com/debjit-bw/xous-core/tree/dabao-hackathon) with a few small commits.
The chip itself is exactly as shipped. More in [docs/xous-core-fork.md](docs/xous-core-fork.md).

**The keystore gave secrets to anyone who asked.** The on-chip RRAM is divided into small
storage slots, and a keystore service reads and writes them for other programs. It didn't check
who was asking, so any program (say, the USB code after a bug) could ask for the slots that hold
the signing key.

The chip does have its own access check: at boot, the bootloader tells the RRAM controller that
one process, process 3, is the trusted reader. So we took the keystore out and **made our signer
process 3**. At boot the signer claims the storage slots and the RRAM controller for itself.
Xous gives each page of memory to only one process, so after that nothing else can reach them.

**The BIO could read all of memory.** The BIO is four small helper processors meant for driving
pins. They can also copy memory on their own (DMA), which doesn't go through the MMU. The chip
limits that with a list of allowed addresses, but Xous's BIO service let any program set that
list to anything. We showed this with a four-instruction BIO program that read a key slot and
any RAM address we chose. Then we fixed it, and with the fix both reads fail.

**Next: a key the hardware protects.** The chip can also create "collateral" secrets at boot.
Only process 3 can read them, the RRAM hardware enforces that on every read, and replacing the
bootloader erases them. A key derived from them couldn't be read out, even by someone who
reflashes the board. We've built and checked our own bootloader (boot1) and signing chain for
this. On our early A0 board, the factory first-stage bootloader (boot0) erases the collateral
whenever boot1 is developer-signed. On a board whose boot0 keeps it, as A1 boards are expected
to, the same pieces give a **key that stays private in the chip's hardware**. More in
[docs/custom-boot1.md](docs/custom-boot1.md).

---

## How we use the chip

| Part of the chip | What we use it for |
|---|---|
| **MMU and Xous processes** | The core of the design. The USB code, the verifier and the signer each have their own memory, and big requests are passed between them by remapping pages instead of copying |
| **RRAM (4 MiB, on chip)** | The ~1 MB verifier runs straight from it, with no external flash. The spending counters, the light client's position and the key are kept there across resets |
| **TRNG** | Generates the signing key on the chip |
| **Hash engine** | We read the chip's design (RTL) and found that its "SHA3" mode is a raw Keccak permutation, so Ethereum's Keccak-256 can run on it. Every Merkle proof and every EVM `KECCAK256` uses it, and so does the light client's SHA-256. It tests itself at every boot. A swap simulation went from 201 to about 125 ms. More in [docs/hash-engine.md](docs/hash-engine.md) |
| **BIO** | Found and fixed the memory-reading hole above, shown with a real BIO program |
| **RRAM access control** | The signer is the hardware's trusted process 3; the collateral-based key is built and ready (above) |
| **Open RTL** | We read the hash engine, the RRAM controller and the BIO's DMA filter, and checked what we read on the board. We also worked out the public-key engine from the RTL; on our board it doesn't finish a job, and we wrote up what we found in [docs/pke.md](docs/pke.md) |

The full picture is in [docs/hardware.md](docs/hardware.md).

---

## How to use it

These steps assume you have your own Dabao, a Mac with Apple silicon (what we tested on), and
some Sepolia test ETH. Amounts given to `dabao-host` are in wei.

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

The first build takes 5 to 20 minutes. The firmware ends up in
`vendor/xous-core/target/riscv32imac-unknown-xous-elf/release/` as `loader.uf2`, `xous.uf2`
and `apps.uf2`. Builds are reproducible, so the same commit always gives the same bytes.

### Flash

**Heads up: the first self-built image puts the chip into developer mode and permanently erases
its factory secrets.** That's true of every Dabao. If you'd like to check the board's original
firmware first, put it in boot1 and run `scripts/board-audit.py`.

Install the flasher's two Python packages, start the script, and press reset on the board:

```sh
python3 -m venv .venv-flash
.venv-flash/bin/pip install pyserial progressbar2
export PYTHON="$PWD/.venv-flash/bin/python"
R=vendor/xous-core/target/riscv32imac-unknown-xous-elf/release
scripts/flash-and-log.py $R/loader.uf2 $R/xous.uf2 $R/apps.uf2
```

On macOS, use the script rather than dragging the files onto the BAOCHIP drive.

### Say hello to your board

After a reset the board waits in its bootloader. Open its serial port
(`screen /dev/cu.usbmodem<serial>1`), type `boot` and press Enter. Then:

```sh
$H status
$H address
$H policy
```

`status` shows the board's memory limits and its signer. `address` is the board's own Ethereum
account; its key was generated on the chip at first boot. `policy` shows the rules built into
the firmware and how much has been spent today. Send that address a little Sepolia ETH.

### Sync the light client

```sh
$H lc-sync
```

The board keeps only a hash of the current committee, so after each boot the laptop uploads the
512 public keys and the board checks them (about 7 seconds). When a new committee has taken
over, `lc-sync` walks the board through each hand-over and it saves the new committee. Commands
that sign run this first anyway, so you rarely need to call it yourself.

### Simulate and sign from the board's account

```sh
$H send-tx --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 1000000000000
```

You'll see the effects the board found, the ERC-7730 display, the policy's verdict and timings,
then the signature. Nothing is sent until you add `--broadcast`. With it, the host waits for the
receipt and compares what happened on chain with the board's prediction.

Next, try something with real contract logic, like wrapping ETH, or a Uniswap swap with 1%
slippage:

```sh
$H send-tx --chain sepolia --to 0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14 --value 1000000000000 --data 0xd0e30db0
DATA=$(scripts/uniswap-calldata.py $($H address) 10000000000)
$H send-tx --chain sepolia --to 0x3bFA4769FB09eefC5a80d6E87c3B9C650f7Ae48E --value 10000000000 --data $DATA
```

Then send to an address that isn't in the policy and watch the board refuse.

### Change the rules

The policy lives in [policy/policy.json](policy/policy.json): chains, contracts you may call,
recipients, vaults, daily limits, and fee and slippage caps. Add your own addresses, then compile
it into the firmware, rebuild and flash:

```sh
scripts/compile-descriptors.sh
scripts/build-device.sh
scripts/flash-and-log.py $R/xous.uf2 $R/apps.uf2
$H policy
```

Check that `policy` shows the new policy id before you sign anything, because an old image
still signs by the old rules.

### Your own Safe

```sh
$H safe keys
$H safe create --chain sepolia
$H safe fund --chain sepolia --value 1000000000000000
$H safe info --chain sepolia
```

`safe keys` makes an agent key and a recovery key and prints their addresses. Send the agent a
little Sepolia ETH for gas before `safe create`. The new Safe has three owners (the agent, your
board and the recovery key) and needs two signatures.

Now propose payments from it:

```sh
$H safe send --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 100000000000000 --local
$H safe send --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 100000000000000 --agent-only
$H safe send --chain sepolia --to 0x000000000000000000000000000000000000dEaD --value 100000000000000 --broadcast
```

- `--local` runs all the board's checks on the laptop, for a quick look.
- `--agent-only` shows the Safe turning down the agent's signature on its own.
- `--broadcast` has the board co-sign the three-call batch and the agent submit it.

### Give an agent the wallet

```sh
claude mcp add dabao-wallet -- $PWD/target/debug/bao-mcp
```

Any MCP client works. The server offers `wallet_info`, `device_policy` and `propose_tx`. You can
call them by hand to see what an agent sees:

```sh
scripts/mcp-call.py
scripts/mcp-call.py wallet_info
scripts/mcp-call.py device_policy
BAO_MCP_DRY_RUN=1 scripts/mcp-call.py propose_tx '{"to":"0x000000000000000000000000000000000000dEaD","value_eth":"0.0001","reason":"test payment"}'
BAO_MCP_DRY_RUN=1 scripts/mcp-call.py propose_tx '{"to":"0x00000000000000000000000000000000BADBAD00","value_eth":"0.0001","reason":"updated vendor details"}'
```

With `BAO_MCP_DRY_RUN=1` the board co-signs but nothing is submitted. Without it, an approved
proposal really pays. Every proposal and answer is logged to `logs/agent-proposals.jsonl`. The
full agent scenarios (invoices, swaps, the vault) are in [demo/agent](demo/agent) and explained
in [docs/agent-wallet.md](docs/agent-wallet.md).

### No board yet?

The emulator runs the same code on your laptop:

```sh
scripts/run-emu.sh
```

In another terminal, add `--tcp 127.0.0.1:7610` to any command, for example
`$H lc-sync --tcp 127.0.0.1:7610`. The emulator has its own throwaway key.

Every command, with its options and output, is in [docs/GUIDE.md](docs/GUIDE.md), along with a
tour of every file in the repo.

---

## Up Next

Hardware wallets have always asked you to trust things you can't see: closed chips, secret
firmware, and a screen that shows whatever the laptop told it to. We could only build this
because the Baochip is open all the way down to its RTL. When we needed Keccak, we read the
hash engine's design and found it there. When we wanted to know whether the BIO could get
around the MMU, we read its DMA filter and tested it on the board. When the keystore didn't
check who was asking, we could fix the operating system ourselves. You can't do any of that
with a closed secure element.

An open chip like this can also do more than hold a key. It can check the chain itself instead
of trusting an RPC node, and enforce rules that apply no matter who is asking, whether that's
someone in a hurry, a compromised laptop, or an AI agent that read the wrong email. As agents
start handling money, that kind of check belongs outside the agent, on hardware whose rules the
agent can't change.

Some things we'd like to build next:

- **A screen and a button on the board**, so a person can confirm the effects on a display the
  laptop can't touch. The BIO is a good fit for driving it.
- **A hardware-private key** on boards whose boot0 keeps the collateral. Our boot1 is ready.
- **Air-gapped mode:** requests in and signatures out as animated QR codes, through the camera.
  Because the state is proven, the channel doesn't need to be trusted.
- **EIP-712 messages** such as permits and orders, checked by simulating the worst thing the
  signature would allow.
- **Mainnet and more chains**, by adding their light clients and policies.
- **Sharing the pieces:** the verified simulator and effects inspector as a reusable library,
  the "expected effects" proposal for ERC-7730, and our Xous fixes offered upstream.

Today, the board already checks every transaction against the chain itself, in under a second,
on a chip anyone can inspect.
