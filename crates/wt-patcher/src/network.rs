//! Point config/network.blk at the local server.
//!
//! Environment names stay as they are: the stock scripts branch on the environment name (for
//! example whether it contains "production"), so renaming it would change client behaviour.
//! Instead every server address is rewritten (`address.rs`), every environment block gets
//! certificate checking turned off, and its login component settings point at the local server.

use wt_blk::{ensure_block, find_param, set_param, BlkBlock, BlkValue};

use crate::address::{redirect_addresses, AddressChange};
use crate::endpoint::{LocalEndpoint, Scheme};

pub const NETWORK_CONFIG_PATH: &str = "config/network.blk";

#[derive(Debug, Clone, Default)]
pub struct NetworkRedirectReport {
    pub environments: Vec<String>,
    pub addresses: Vec<AddressChange>,
}

pub fn redirect_network_config(
    root: &mut BlkBlock,
    endpoint: &LocalEndpoint,
    local_registration: bool,
) -> NetworkRedirectReport {
    let addresses = redirect_addresses(root, endpoint, &[]);
    let mut environments = Vec::new();
    for environment in &mut root.blocks {
        if find_param(environment, "charServer").is_none() {
            continue;
        }
        environments.push(environment.name.to_string_lossy().into_owned());
        configure_environment(environment, endpoint, local_registration);
    }
    NetworkRedirectReport {
        environments,
        addresses,
    }
}

fn configure_environment(
    environment: &mut BlkBlock,
    endpoint: &LocalEndpoint,
    local_registration: bool,
) {
    set_param(environment, "enableSslCertCheck", BlkValue::Bool(false));
    // The local store page. The stock value carries URL tags; here only auto_local, so
    // scripts/onlineShop/url.nut adds ?skin_lang=<game language> and opens it in the built-in
    // browser. No auto_login: that goes through Gaijin's login.
    set_param(
        environment,
        "webstoreURL",
        BlkValue::String(
            format!(
                "auto_local http://{}:{}/store",
                endpoint.host, endpoint.port
            )
            .into(),
        ),
    );
    if local_registration {
        set_param(
            environment,
            "signUpURL",
            BlkValue::String(
                format!(
                    "auto_local http://{}:{}/register",
                    endpoint.host, endpoint.port
                )
                .into(),
            ),
        );
    }
    let login = ensure_block(environment, "yuplay");
    for (key, value) in login_overrides(endpoint) {
        set_param(login, key, BlkValue::String(value.into()));
    }
}

/// URL settings of an environment block's `yuplay` sub-block, which the game hands to its
/// login component. The URL keys get a local URL built from the login component's default
/// address for that key, so the local server sees which login request was meant.
///
/// Host-only keys (authHost, ssoHost, storeApiHost, authFallbackHost) and `fallbackIP` are
/// intentionally not set: they would keep port 443 and strip the original Host/SNI, which the
/// network hook needs to route the connection. The bare Gaijin host names stay in place.
pub fn login_overrides(endpoint: &LocalEndpoint) -> Vec<(&'static str, String)> {
    const URL_DEFAULTS: &[(&str, &str, &str)] = &[
        ("loginURL", "auth.gaijinent.com", "/login.php"),
        ("tagUserURL", "auth.gaijinent.com", "/tag.php"),
        ("userStokenURL", "api.gaijinent.com", "/user_stoken.php"),
        ("stokenLoginURL", "api.gaijinent.com", "/login_stoken.php"),
        (
            "versionURL",
            "yupmaster.gaijinent.com",
            "/yuitem/get_version.php",
        ),
        ("yupURL", "yupmaster.gaijinent.com", "/yuitem/get_yup.php"),
    ];
    URL_DEFAULTS
        .iter()
        .map(|(key, host, path)| (*key, endpoint.local_url(host, path, Scheme::Http)))
        .collect()
}
