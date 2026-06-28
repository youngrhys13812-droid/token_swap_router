# token_swap_router

## Project Title
token_swap_router

## Project Description
`token_swap_router` is a minimal on-chain **DEX aggregator / router** built on
Stellar Soroban. Liquidity providers register their pools with a quoted
exchange rate (in basis points), and any user can ask the router to find the
best pool for a given `token_in -> token_out` pair, execute a swap against it
under their own signature, and have the trade recorded on-chain. The contract
is intentionally rate-based rather than reserve-based: it is meant to
demonstrate the *router* pattern (admin-managed pool registry, route
discovery, fee accounting, per-user history) rather than a full AMM.

## Project Vision
Modern DeFi users should not have to inspect every pool on-chain just to get
the best price for a swap. The vision for `token_swap_router` is to evolve
this prototype into a lightweight, gas-friendly routing primitive that any
Soroban DEX frontend can plug into: a single contract call returns the best
quoted pool, executes the swap, and writes an auditable trail of every trade
ever routed through it. Long term, the same shape can wrap real AMM pools,
multi-hop routes, and cross-asset quotes.

## Key Features
- **Admin-managed pool registry** — `register_pool` stores a pool's operator,
  token pair, rate (bps), and available liquidity. Each pool is assigned a
  monotonic numeric id.
- **Best-route discovery** — `find_best_route` linearly scans the registry
  and returns the id of the pool with the highest `rate_bps` for a given
  token pair. `quote_best_route` returns the full pool struct.
- **Authorized swap execution** — `execute_swap` requires the user's
  signature, debits a configurable protocol fee, updates pool liquidity,
  records per-user lifetime volume, and appends the trade to an on-chain
  history map.
- **Persistent on-chain history** — every swap is stored as a `RouteRecord`
  and can be fetched by index or returned as the last `N` records through
  `recent_routes`.
- **Read-only views** — `pool_count`, `history_len`, `user_volume`,
  `get_pool`, and `get_history` expose the router's state without requiring
  any authorization, so a frontend can render dashboards for free.

## Contract

- **Network:** Stellar Testnet (Public)
- **Scope:** finance dApp — see `contracts/token_swap_router/src/lib.rs` for the full token_swap_router business logic.
- **Functions exposed:** see `Key Features` above and the `pub fn` list in `lib.rs`.
- **Contract ID:** `CBNEVWBXEWDFTWSI4V4T3VG4PEZ7ULZ7DRYDGJXCZCVIK3CND3AZWUCF`
- **Explorer template:** `https://stellar.expert/explorer/testnet/tx/a5b293f77d6293f3f545111b6c502eb7e285468197371f032e9f55af7955f16d`

## Future Scope
- **Real AMM math** — replace the flat `rate_bps` quote with constant-product
  (x*y=k) or concentrated-liquidity math, and pull reserves from on-chain
  Stellar Classic DEX order books.
- **Multi-hop routing** — extend `find_best_route` to chain two or three
  pools together (e.g. `A -> X -> B`) when no direct route exists.
- **Slippage protection** — accept a `min_amount_out` parameter on
  `execute_swap` and revert the transaction if the quoted route can no
  longer satisfy it.
- **Fee accounting & admin withdrawals** — let the admin sweep the
  accumulated protocol fees to a treasury address, with on-chain accounting.
- **Frontend dApp** — a small React + Freighter UI that calls
  `find_best_route` and `execute_swap`, displaying best rate, expected
  output, and the user's lifetime volume.
- **Cross-contract calls** — integrate with the Stellar Asset Contract to
  perform real SAC `transfer` calls inside `execute_swap`, turning the
  router from a quote engine into a fully settling aggregator.

## Profile

- **Name:** <!-- Fill github name -->
- **Project:** `token_swap_router` (finance)
- **Built with:** Soroban SDK 25, Rust, Stellar Testnet
