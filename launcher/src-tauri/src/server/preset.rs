//! The PSA XI server settings: the same XI_* overrides the live PSA XI server
//! sets in its docker-compose.yml, plus the settings the launcher adds on top
//! (PSAXI_* values handled by the launcher, the dashboard and the DB).
//!
//! Effective value of a setting = player override, else this preset, else
//! LandSandBoat's default (schema/settings.json in the server bundle).

/// XI_* overrides of the PSA XI server (LandSandBoat reads them natively).
pub const PSA_PRESET: &[(&str, &str)] = &[
    ("XI_MAIN_NEW_CHARACTER_CUTSCENE", "0"),
    ("XI_MAIN_EXP_RATE", "3"),
    ("XI_MAIN_BOOK_EXP_RATE", "3"),
    ("XI_MAIN_ROE_EXP_RATE", "3"),
    ("XI_MAP_EXP_RATE", "3"),
    ("XI_MAP_EXP_LOSS_RATE", "0"),
    ("XI_MAP_SKILLUP_AMOUNT_MULTIPLIER", "8"),
    ("XI_MAP_CRAFT_CHANCE_MULTIPLIER", "3"),
    ("XI_MAP_BASE_SPEED", "64"),
    ("XI_MAP_SPEED_LIMIT", "102"),
    ("XI_MAIN_START_GIL", "10000"),
    ("XI_MAIN_UNLOCK_OUTPOST_WARPS", "2"),
    ("XI_MAP_MAX_MERIT_POINTS", "75"),
    ("XI_MAP_AH_BASE_FEE_SINGLE", "0"),
    ("XI_MAP_AH_BASE_FEE_STACKS", "0"),
    ("XI_MAP_AH_TAX_RATE_SINGLE", "0"),
    ("XI_MAP_AH_TAX_RATE_STACKS", "0"),
    ("XI_MAP_CRAFT_HQ_CHANCE_MULTIPLIER", "2"),
    ("XI_MAP_FISHING_ENABLE", "true"),
    ("XI_MAP_FISHING_SKILL_MULTIPLIER", "3"),
    ("XI_MAP_HEALING_TICK_DELAY", "3"),
    ("XI_MAIN_NM_LOTTERY_CHANCE", "1000"),
    ("XI_MAP_CRAFT_COMMON_CAP", "1100"),
    // Launcher-handled extras (not LandSandBoat settings).
    ("PSAXI_SP_ABILITY_RECAST", "120"),
    ("PSAXI_AH_MARKET", "true"),
    ("PSAXI_AH_BUY_DELAY_MIN", "0"),
    ("PSAXI_AH_BUY_CAP", "50000"),
    ("PSAXI_AH_PRICE_BAND", "0.1"),
    ("PSAXI_AH_ENDGAME_CRAFT_SKILL", "100"),
    ("PSAXI_ALLOW_REGISTRATION", "true"),
];

/// Retail values of the launcher-handled extras (used by "LandSandBoat defaults").
pub const RETAIL_EXTRAS: &[(&str, &str)] = &[
    ("PSAXI_SP_ABILITY_RECAST", "3600"),
    ("PSAXI_AH_MARKET", "false"),
];

/// Settings that must stay as the launcher sets them (network plumbing).
pub fn is_reserved(env: &str) -> bool {
    env.starts_with("XI_NETWORK_SQL_")
        || matches!(
            env,
            "XI_NETWORK_ZMQ_IP"
                | "XI_NETWORK_ZMQ_PORT"
                | "XI_NETWORK_LOGIN_DATA_IP"
                | "XI_NETWORK_LOGIN_VIEW_IP"
                | "XI_NETWORK_LOGIN_AUTH_IP"
                | "XI_NETWORK_LOGIN_DATA_PORT"
                | "XI_NETWORK_LOGIN_VIEW_PORT"
                | "XI_NETWORK_LOGIN_AUTH_PORT"
                | "XI_NETWORK_MAP_PORT"
                | "XI_NETWORK_SEARCH_PORT"
        )
}

/// A setting name the launcher accepts from the player.
pub fn valid_env_name(env: &str) -> bool {
    (env.starts_with("XI_") || env.starts_with("PSAXI_"))
        && env.len() < 96
        && env.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && !is_reserved(env)
}

/// A setting value the launcher accepts (single line, no NULs).
pub fn valid_env_value(v: &str) -> bool {
    v.len() < 4096 && !v.contains(['\0', '\n', '\r'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_names_are_valid() {
        for (k, v) in PSA_PRESET {
            assert!(valid_env_name(k), "{k}");
            assert!(valid_env_value(v), "{k}");
        }
    }

    #[test]
    fn network_plumbing_is_reserved() {
        assert!(!valid_env_name("XI_NETWORK_SQL_PASSWORD"));
        assert!(!valid_env_name("XI_NETWORK_ZMQ_IP"));
        assert!(valid_env_name("XI_MAP_EXP_RATE"));
        assert!(!valid_env_name("PATH"));
        assert!(!valid_env_name("XI_map"));
    }
}
