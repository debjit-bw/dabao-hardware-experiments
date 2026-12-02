# Safe co-signer: the board as one owner of a shared wallet

A [Safe](https://safe.global) is a smart-contract wallet that needs several owners to sign. Ours
is a **2-of-3 Safe** on Sepolia, and the Dabao is one of the owners:

| Owner | Who | Where the key lives |
|---|---|---|
| agent `0x124b…A515` | an AI agent or app that proposes and sends | a hot key on the laptop |
| Dabao `0x7813…F986` | the board, which co-signs only what passes its checks | the chip's RRAM, held by the signer process |
| recovery `0x6a65…6250` | the human, to override or recover | meant to be offline |

Safe: [`0x2658…8fd9`](https://sepolia.etherscan.io/address/0x265871a72567419AE2f799a1288271C09B589fd9).

The agent can propose anything, but its signature alone is only 1 of the 2 needed, so the Safe
refuses it. The second signature has to come from the board, and the board signs only after
its own checks.

## What the board checks before co-signing

1. **It runs the call as the Safe**, on [proven state](verified-simulation.md): the same
   simulation as for its own account, with the Safe as the sender.
2. **[Clear signing](clear-signing.md):** everything that happens to the Safe's assets is shown.
3. **[Policy](policy.md)** with the Safe as the spender. The Safe and the board's own account
   share one daily budget.
4. **The Safe's own settings, read from proven storage:**
   - it's a standard Safe (version 1.4.1);
   - the board is still an owner;
   - at least 2 signatures are required, so the other two owners together are the only way
     around the board (the intended human override);
   - no modules, which could move funds with no signatures at all;
   - no transaction guard the board doesn't know about;
   - the Safe's nonce, read here rather than taken from the laptop, so the laptop can't choose
     which transaction gets signed.
5. **The signer builds the hash itself.** It computes the Safe transaction hash from the
   approved details and signs that. It never signs a hash the laptop hands it.

What the board actually signs is a three-step batch with an
[on-chain check](postcondition.md) at the end, not the bare call.

After signing, the laptop checks the board's signature against the Safe's own transaction hash,
adds the agent's signature and sends it. When it lands, the laptop compares the events on chain
with the board's prediction.

## On the board (Sepolia, 2026-11-22)

These runs came before the on-chain check was added; [postcondition.md](postcondition.md) has
the later ones.

| Request | Result |
|---|---|
| Safe pays 0.0001 ETH to `0x…dEaD` | co-signed and [executed](https://sepolia.etherscan.io/tx/0xca9e49b3d26e28c5537b50f3e1a3251789e8af873664b7cdf721595748fca98a); events matched; 0.58 s round trip |
| Safe pays 0.0015 ETH to `0x…BADBAD00` (the prompt-injected "send it to me") | **refused**: not an allowed recipient. The Safe kept its funds |
| the agent alone, the same payment | the Safe itself refuses: 1 of 2 signatures |
| Safe wraps 0.0001 ETH | co-signed as "Wrap ETH" and [executed](https://sepolia.etherscan.io/tx/0x8321d1cec85a963c65dbbe733b38ddf44d72a0bd8ba559f3752bdaee5f23dd76); events matched |

## Commands

```sh
dabao-host safe keys
dabao-host safe create --chain sepolia
dabao-host safe fund --chain sepolia --value WEI
dabao-host safe info --chain sepolia
dabao-host safe send --chain sepolia --to ADDR --value WEI --broadcast
dabao-host safe send --chain sepolia --to ADDR --value WEI --agent-only
```

Every option, with examples: [GUIDE.md](GUIDE.md#15-command-reference).

## Limits

- **The agent and recovery keys together can act without the board.** That's the intended
  human override, so the recovery key really has to be offline. In the demo it sits on the same
  laptop as the agent key.
- **The on-chain check covers balances and Safe settings,** not approvals or other assets.
