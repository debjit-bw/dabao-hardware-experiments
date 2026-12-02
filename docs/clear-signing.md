# Clear signing: everything that happens must be shown

The board signs only if **every effect of the simulated transaction is explained by something
the user is shown**.

"What is shown" comes from [ERC-7730](https://eips.ethereum.org/EIPS/eip-7730), a standard for
describing how a wallet should display a contract call ("Swap 0.01 ETH for at least 30 USDC").
"Every effect" comes from the [effects inspector](effects-inspector.md). ERC-7730 says how to
display a call, not what the call may do. Comparing the two is our addition, and we'd like to
propose it as an "expected effects" extension to the standard.

Code: `crates/clear-sign` (the check), `descriptors/` (the descriptions, as JSON),
`host/dabao-host/src/descriptors.rs` (compiles them for the firmware).

## The rules

| Refused when |
|---|
| **Blind signing:** the call has data, but there's no description for that contract or function |
| **Hidden loss:** the sender loses more of an asset than any amount shown for it |
| **Hidden approval:** the sender grants an allowance or NFT approval to an address that isn't shown, or a bigger allowance than shown |
| **Hidden takeover:** ownership or a proxy's code or admin moves to an address that isn't shown |
| **Unexplained change:** a contract's storage changed and nothing explains it |
| **Nothing to sign:** the transaction reverts |

The ETH value of a transaction always counts as shown, since every wallet shows it.

## Descriptions live in the firmware

The descriptions are compiled into the firmware (4.5 KB, with the token list). If the laptop
could send its own at signing time, it could send one that hides the dangerous fields. A
description applies only to the contract addresses it names.

| Description | Functions | Source |
|---|---|---|
| Uniswap SwapRouter02 (mainnet and Sepolia) | four swap functions | the official ERC-7730 registry |
| WETH (mainnet and Sepolia) | deposit, withdraw, transfer, approve | written for this project |
| DemoPayRouter, DemoVault (Sepolia) | pay; deposit, redeem | written for this project |

## Multicalls

Uniswap's router wraps most swaps in `multicall(deadline, [calls])`, and the registry has no
description for that wrapper. So on its own, the registry can't clear-sign one of the most
common transactions. We treat a multicall as the list of calls inside it: each inner call must
match a function of the same description, and everything any of them shows counts as shown.
An inner call with no description is refused.

## Results

The laptop tests pass on three real mainnet transactions, including the exact replay of a
mined swap inside a multicall. They refuse made-up cases: losing more than shown, a different
token, an allowance to someone not shown, an ownership change, unexplained storage, an unknown
contract or function, and a revert.

On Sepolia, the board clear-signed ETH transfers, WETH wraps and transfers, and two Uniswap
swaps, a [direct one](https://sepolia.etherscan.io/tx/0xffab26994b6096a1fda6315e2c6d653733e3051e82bdf442a2d055811550d716)
and one [inside a multicall](https://sepolia.etherscan.io/tx/0x4148ce5b1a520f0ff8a09f906c871dfe1300824889b9723b14d8831957dde1ad).
The on-chain results matched the board's prediction.

## Details

- **Token names and decimals** are shown only for tokens in the firmware's own list. Others
  appear in raw units with their address. Adding a token means a firmware update, on purpose.
- **Slippage:** if a shown minimum is below what the simulation produced, the display adds the
  simulated amount ("simulated: X, N% lower"). The [policy](policy.md) decides whether that's
  too much. On one real mainnet swap the minimum was 0.
- The display also includes the simulated network fee and the maximum fee.
- **Not yet:** EIP-712 signatures (Permit2, UniswapX orders). There is no screen on the board
  yet, so today "shown" means what the board computes for display, and the laptop prints it.
