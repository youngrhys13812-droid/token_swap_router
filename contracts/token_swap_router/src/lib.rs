#![no_std]

//! # token_swap_router
//!
//! A minimal Soroban DEX aggregator / router. The contract keeps an
//! in-memory registry of mocked liquidity pools, picks the pool with the
//! best quoted rate for a given `token_in -> token_out` pair, and records
//! every successful swap so that per-user lifetime volume can be queried.
//!
//! No real XLM / SAC transfer is performed — this is a rate-aggregator
//! prototype that demonstrates routing, authorization, and persistent
//! on-chain history.

use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Map, Symbol, Vec};

/// One basis point is 0.01%. `10_000` bps therefore represents a 1:1 rate.
const BPS_DENOMINATOR: u32 = 10_000;

/// Fixed protocol fee charged on every swap, in basis points (30 bps = 0.30%).
const PROTOCOL_FEE_BPS: u32 = 30;

/// Storage keys
const ADMIN: Symbol = Symbol::short("ADMIN");
const POOLS: Symbol = Symbol::short("POOLS");
const POOL_CNT: Symbol = Symbol::short("POOL_CNT");
const VOLUMES: Symbol = Symbol::short("VOLUMES");
const HISTORY: Symbol = Symbol::short("HISTORY");
const HISTORY_CNT: Symbol = Symbol::short("HIST_CNT");

/// A mocked liquidity pool registered with the router.
#[contracttype]
#[derive(Clone)]
pub struct Pool {
    /// Identifier of the pool operator (creator / LP).
    pub pool: Address,
    /// Symbol for the "in" side token.
    pub token_a: Symbol,
    /// Symbol for the "out" side token.
    pub token_b: Symbol,
    /// Quoted rate expressed in basis points: 1 unit of `token_a` =
    /// `rate_bps / 10_000` units of `token_b`.
    pub rate_bps: u32,
    /// Total amount of `token_b` that this pool can currently quote for.
    pub liquidity: u64,
}

/// One historical swap event, indexed by an ever-increasing counter.
#[contracttype]
#[derive(Clone)]
pub struct RouteRecord {
    pub user: Address,
    pub pool_id: u32,
    pub token_in: Symbol,
    pub token_out: Symbol,
    pub amount_in: u64,
    pub amount_out: u64,
}

#[contract]
pub struct TokenSwapRouter;

#[contractimpl]
impl TokenSwapRouter {
    // ------------------------------------------------------------------
    // Initialization & admin
    // ------------------------------------------------------------------

    /// Initialize the router. Must be called exactly once.
    /// Stores the contract admin used to authorize pool registration.
    pub fn init(env: Env, admin: Address) {
        if env.storage().instance().has(&ADMIN) {
            panic!("already initialized");
        }
        env.storage().instance().set(&ADMIN, &admin);
        env.storage().instance().set(&POOL_CNT, &0u32);
        env.storage().instance().set(&HISTORY_CNT, &0u32);
    }

    /// Returns the address that owns admin rights on this router.
    pub fn admin(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&ADMIN)
            .expect("not initialized")
    }

    // ------------------------------------------------------------------
    // Pool registry
    // ------------------------------------------------------------------

    /// Register a new liquidity pool. Only the contract admin may call this.
    /// Returns the freshly assigned numeric pool id.
    pub fn register_pool(
        env: Env,
        pool: Address,
        token_a: Symbol,
        token_b: Symbol,
        rate_bps: u32,
        liquidity: u64,
    ) -> u32 {
        Self::admin(env.clone()).require_auth();

        if rate_bps == 0 {
            panic!("rate must be > 0");
        }
        if liquidity == 0 {
            panic!("liquidity must be > 0");
        }
        if token_a == token_b {
            panic!("token_a and token_b must differ");
        }

        let mut pools: Map<u32, Pool> = env
            .storage()
            .instance()
            .get(&POOLS)
            .unwrap_or(Map::new(&env));

        let id: u32 = env.storage().instance().get(&POOL_CNT).unwrap_or(0u32);
        pools.set(
            id,
            Pool {
                pool,
                token_a,
                token_b,
                rate_bps,
                liquidity,
            },
        );

        env.storage().instance().set(&POOLS, &pools);
        env.storage().instance().set(&POOL_CNT, &(id + 1));

        id
    }

    /// Read a single pool by id. Panics if the pool does not exist.
    pub fn get_pool(env: Env, pool_id: u32) -> Pool {
        let pools: Map<u32, Pool> = env
            .storage()
            .instance()
            .get(&POOLS)
            .unwrap_or(Map::new(&env));
        pools.get(pool_id).expect("pool not found")
    }

    /// Total number of pools that have ever been registered.
    pub fn pool_count(env: Env) -> u32 {
        env.storage().instance().get(&POOL_CNT).unwrap_or(0u32)
    }

    // ------------------------------------------------------------------
    // Routing
    // ------------------------------------------------------------------

    /// Scan every registered pool that quotes `token_in -> token_out`
    /// and return the id of the one offering the highest `rate_bps`.
    /// Returns `None` (i.e. panics with a clear message) when no matching
    /// pool is found.
    pub fn find_best_route(env: Env, token_in: Symbol, token_out: Symbol) -> u32 {
        let pools: Map<u32, Pool> = env
            .storage()
            .instance()
            .get(&POOLS)
            .unwrap_or(Map::new(&env));
        let count: u32 = env.storage().instance().get(&POOL_CNT).unwrap_or(0u32);

        let mut best_id: u32 = 0;
        let mut best_rate: u32 = 0;
        let mut found = false;

        for id in 0..count {
            if let Some(p) = pools.get(id) {
                if p.token_a == token_in && p.token_b == token_out && p.rate_bps > best_rate {
                    best_rate = p.rate_bps;
                    best_id = id;
                    found = true;
                }
            }
        }

        if !found {
            panic!("no route found");
        }
        best_id
    }

    /// Same as [`find_best_route`], but returns the chosen pool struct so
    /// a caller can also display the rate / liquidity without a follow-up
    /// `get_pool` call.
    pub fn quote_best_route(env: Env, token_in: Symbol, token_out: Symbol) -> Pool {
        let id = Self::find_best_route(env.clone(), token_in, token_out);
        Self::get_pool(env, id)
    }

    // ------------------------------------------------------------------
    // Swap execution
    // ------------------------------------------------------------------

    /// Execute a swap of `amount_in` units of `pool.token_a` for
    /// `pool.token_b` on the given `pool_id`, debiting the user's
    /// lifetime volume and recording the route in history.
    /// Returns the amount of `token_b` credited to the user (post-fee).
    pub fn execute_swap(
        env: Env,
        user: Address,
        pool_id: u32,
        amount_in: u64,
    ) -> u64 {
        user.require_auth();
        if amount_in == 0 {
            panic!("amount_in must be > 0");
        }

        let mut pools: Map<u32, Pool> = env
            .storage()
            .instance()
            .get(&POOLS)
            .unwrap_or(Map::new(&env));
        let mut pool = pools.get(pool_id).expect("pool not found");

        if pool.liquidity < amount_in {
            panic!("insufficient pool liquidity");
        }

        // amount_out = amount_in * rate_bps / BPS_DENOMINATOR
        let gross = amount_in
            .checked_mul(pool.rate_bps as u64)
            .expect("amount overflow");
        let gross_out = gross / BPS_DENOMINATOR as u64;

        // Deduct protocol fee in basis points.
        let fee = gross_out
            .checked_mul(PROTOCOL_FEE_BPS as u64)
            .expect("fee overflow")
            / BPS_DENOMINATOR as u64;
        let amount_out = gross_out.checked_sub(fee).expect("underflow on fee");

        // Update pool liquidity (mocked: we only track how much of token_a
        // has flowed in for quoting purposes).
        pool.liquidity = pool.liquidity.checked_sub(amount_in).unwrap();
        pools.set(pool_id, pool.clone());
        env.storage().instance().set(&POOLS, &pools);

        // Update user lifetime volume.
        let mut volumes: Map<Address, u64> = env
            .storage()
            .instance()
            .get(&VOLUMES)
            .unwrap_or(Map::new(&env));
        let prev = volumes.get(user.clone()).unwrap_or(0u64);
        volumes.set(
            user.clone(),
            prev.checked_add(amount_in).expect("volume overflow"),
        );
        env.storage().instance().set(&VOLUMES, &volumes);

        // Append to history.
        let mut history: Map<u32, RouteRecord> = env
            .storage()
            .instance()
            .get(&HISTORY)
            .unwrap_or(Map::new(&env));
        let hidx: u32 = env
            .storage()
            .instance()
            .get(&HISTORY_CNT)
            .unwrap_or(0u32);
        history.set(
            hidx,
            RouteRecord {
                user: user.clone(),
                pool_id,
                token_in: pool.token_a.clone(),
                token_out: pool.token_b.clone(),
                amount_in,
                amount_out,
            },
        );
        env.storage().instance().set(&HISTORY, &history);
        env.storage().instance().set(&HISTORY_CNT, &(hidx + 1));

        amount_out
    }

    // ------------------------------------------------------------------
    // Read-only views
    // ------------------------------------------------------------------

    /// Lifetime (cumulative) amount of `token_in` that `user` has swapped
    /// through this router.
    pub fn user_volume(env: Env, user: Address) -> u64 {
        let volumes: Map<Address, u64> = env
            .storage()
            .instance()
            .get(&VOLUMES)
            .unwrap_or(Map::new(&env));
        volumes.get(user).unwrap_or(0u64)
    }

    /// Number of historical swap records the router has stored.
    pub fn history_len(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&HISTORY_CNT)
            .unwrap_or(0u32)
    }

    /// Fetch a single historical swap record by its index.
    pub fn get_history(env: Env, index: u32) -> RouteRecord {
        let history: Map<u32, RouteRecord> = env
            .storage()
            .instance()
            .get(&HISTORY)
            .unwrap_or(Map::new(&env));
        history.get(index).expect("history index out of range")
    }

    /// Return the last `n` history records (oldest -> newest). Panics if
    /// `n` exceeds the total history length.
    pub fn recent_routes(env: Env, n: u32) -> Vec<RouteRecord> {
        let total = Self::history_len(env.clone());
        if n > total {
            panic!("not enough history");
        }
        let start = total - n;
        let mut out: Vec<RouteRecord> = Vec::new(&env);
        for i in start..total {
            out.push_back(Self::get_history(env.clone(), i));
        }
        out
    }
}
