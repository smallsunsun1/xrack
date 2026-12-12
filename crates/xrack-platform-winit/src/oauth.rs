//! One browser-based OAuth authorization-code transaction with PKCE.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use url::{Url, form_urlencoded};

const PARAMETERS: &[&str] = &[
    "client_id",
    "redirect_uri",
    "response_type",
    "response_mode",
    "scope",
    "state",
    "code_challenge",
    "code_challenge_method",
    "request",
    "request_uri",
];

/// A code and its original PKCE verifier for the application's token exchange.
/// Keep these values in memory and send them only to the configured token endpoint.
pub struct AuthorizationCode {
    pub code: String,
    pub verifier: String,
    pub redirect_uri: String,
}

pub enum AuthorizationResponse {
    Code(AuthorizationCode),
    Denied(String),
}

struct Pending {
    state: String,
    verifier: String,
}

/// Open `authorization_url()` in the system browser and pass incoming app links
/// to `receive`. Each instance accepts at most one response.
pub struct BrowserAuthorization {
    url: Url,
    redirect_uri: String,
    pending: Option<Pending>,
}

impl BrowserAuthorization {
    /// Begin an authorization-code request with fresh state and a PKCE S256 challenge.
    pub fn begin(
        endpoint: &str,
        client_id: &str,
        redirect_uri: &str,
        scope: &str,
    ) -> Result<Self, &'static str> {
        let mut random = [0; 64];
        getrandom::fill(&mut random)
            .map_err(|_| "Could not generate OAuth transaction secrets.")?;
        Self::build(endpoint, client_id, redirect_uri, scope, &random)
    }

    fn build(
        endpoint: &str,
        client_id: &str,
        redirect_uri: &str,
        scope: &str,
        random: &[u8; 64],
    ) -> Result<Self, &'static str> {
        let mut url = parse_uri(endpoint)?;
        if url.scheme() != "https" || url.host().is_none() {
            return Err("The authorization endpoint must use HTTPS.");
        }
        if url
            .query_pairs()
            .any(|(name, _)| PARAMETERS.contains(&name.as_ref()))
        {
            return Err("Set OAuth transaction parameters through the authorization API.");
        }
        validate_redirect(redirect_uri)?;
        if client_id.is_empty() || client_id.chars().any(char::is_control) {
            return Err("Provide a valid OAuth client identifier.");
        }
        if !scope.is_empty() && !scope.split(' ').all(valid_scope_token) {
            return Err("OAuth scopes must be space-delimited scope tokens.");
        }
        let state = URL_SAFE_NO_PAD.encode(&random[..32]);
        let verifier = URL_SAFE_NO_PAD.encode(&random[32..]);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("client_id", client_id)
                .append_pair("redirect_uri", redirect_uri)
                .append_pair("response_type", "code")
                .append_pair("state", &state)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256");
            if !scope.is_empty() {
                query.append_pair("scope", scope);
            }
        }
        Ok(Self {
            url,
            redirect_uri: redirect_uri.into(),
            pending: Some(Pending { state, verifier }),
        })
    }

    pub fn authorization_url(&self) -> &str {
        self.url.as_str()
    }

    /// Clear the pending transaction. Late redirects will be ignored.
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// Accept the exact registered redirect with the matching, unused state.
    /// An unrelated or malformed link leaves the active transaction intact.
    pub fn receive(&mut self, callback: &str) -> Option<AuthorizationResponse> {
        let pending = self.pending.as_ref()?;
        if callback.chars().any(|character| {
            character.is_control() || character.is_whitespace() || character == '#'
        }) {
            return None;
        }
        let separator = if self.redirect_uri.contains('?') {
            '&'
        } else {
            '?'
        };
        let query = callback
            .strip_prefix(&self.redirect_uri)?
            .strip_prefix(separator)?;
        let (mut state, mut code, mut error) = (None, None, None);
        for (name, value) in form_urlencoded::parse(query.as_bytes()) {
            let field = match name.as_ref() {
                "state" => &mut state,
                "code" => &mut code,
                "error" => &mut error,
                // A fragment or implicit response cannot be used for a code exchange.
                "access_token" | "id_token" => return None,
                _ => continue,
            };
            if value.is_empty()
                || value.chars().any(char::is_control)
                || field.replace(value).is_some()
            {
                return None;
            }
        }
        if !bool::from(state?.as_bytes().ct_eq(pending.state.as_bytes())) {
            return None;
        }
        match (code, error) {
            (Some(code), None) => {
                let pending = self.pending.take()?;
                Some(AuthorizationResponse::Code(AuthorizationCode {
                    code: code.into_owned(),
                    verifier: pending.verifier,
                    redirect_uri: self.redirect_uri.clone(),
                }))
            }
            (None, Some(error)) if valid_scope_token(&error) => {
                self.cancel();
                Some(AuthorizationResponse::Denied(error.into_owned()))
            }
            _ => None,
        }
    }
}

fn parse_uri(value: &str) -> Result<Url, &'static str> {
    if value
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
        || value.contains('#')
    {
        return Err("Provide an encoded OAuth URI without a fragment.");
    }
    let url = Url::parse(value).map_err(|_| "Provide an absolute OAuth URI.")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("OAuth URIs must not contain credentials.");
    }
    Ok(url)
}

fn validate_redirect(value: &str) -> Result<(), &'static str> {
    let url = parse_uri(value)?;
    let private_scheme =
        url.scheme().contains('.') && url.scheme().split('.').all(|label| !label.is_empty());
    if !(private_scheme && !url.cannot_be_a_base()
        || url.scheme() == "https" && url.host().is_some())
    {
        return Err("Use an app-claimed HTTPS redirect or a reverse-domain app scheme.");
    }
    if url.query_pairs().any(|(name, _)| {
        matches!(
            name.as_ref(),
            "state" | "code" | "error" | "access_token" | "id_token"
        )
    }) {
        return Err("The registered redirect must not contain OAuth response parameters.");
    }
    Ok(())
}

fn valid_scope_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| matches!(byte, b'!' | b'#'..=b'[' | b']'..=b'~'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENDPOINT: &str = "https://server.example/authorize?prompt=select_account";
    const REDIRECT: &str = "dev.xrack.example:/login";

    #[test]
    fn browser_receives_an_s256_challenge_and_each_callback_is_used_once() {
        let mut flow = BrowserAuthorization::build(
            ENDPOINT,
            "desktop & mobile",
            REDIRECT,
            "read write",
            &[23; 64],
        )
        .expect("valid OAuth request");
        let values: std::collections::BTreeMap<_, _> =
            flow.url.query_pairs().into_owned().collect();
        let state = &values["state"];
        let verifier = URL_SAFE_NO_PAD.encode([23; 32]);
        assert_eq!(values["client_id"], "desktop & mobile");
        assert_eq!(values["prompt"], "select_account");
        assert_eq!(values["code_challenge_method"], "S256");
        assert_eq!(
            values["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
        );
        assert!(
            !flow
                .url
                .as_str()
                .contains(&format!("code_verifier={verifier}"))
        );
        let callback = format!("{REDIRECT}?code=a%2B%26b&state={state}");
        let Some(AuthorizationResponse::Code(response)) = flow.receive(&callback) else {
            panic!("expected a code");
        };
        assert_eq!(response.code, "a+&b");
        assert_eq!(response.verifier, verifier);
        assert_eq!(response.redirect_uri, REDIRECT);
        assert!(flow.receive(&callback).is_none());
    }

    #[test]
    fn rejects_unrelated_malformed_and_forged_callbacks_without_consuming_the_request() {
        let mut flow = BrowserAuthorization::begin(ENDPOINT, "client", REDIRECT, "")
            .expect("valid OAuth request");
        let state = flow
            .pending
            .as_ref()
            .expect("pending authorization")
            .state
            .clone();
        for callback in [
            format!("dev.xrack.example:/elsewhere?code=a&state={state}"),
            format!("{REDIRECT}-lookalike?code=a&state={state}"),
            format!("{REDIRECT}?code=a&code=b&state={state}"),
            format!("{REDIRECT}?code=a&state={state}&state={state}"),
            format!("{REDIRECT}?code=a&state={state}#fragment"),
            format!("{REDIRECT}?code=a&state={state}&access_token=unexpected"),
            format!("{REDIRECT}?error=access_denied&code=a&state={state}"),
            format!("{REDIRECT}?code=a&state=wrong"),
        ] {
            assert!(flow.receive(&callback).is_none());
        }
        let denial = format!("{REDIRECT}?error=access_denied&state={state}");
        assert!(
            matches!(flow.receive(&denial), Some(AuthorizationResponse::Denied(error)) if error == "access_denied")
        );
        assert!(flow.receive(&denial).is_none());
    }

    #[test]
    fn validates_transaction_endpoints_and_cancel() {
        assert!(
            BrowserAuthorization::begin("http://server.example/login", "client", REDIRECT, "")
                .is_err()
        );
        assert!(
            BrowserAuthorization::begin(
                "https://server.example/login?state=old",
                "client",
                REDIRECT,
                ""
            )
            .is_err()
        );
        assert!(
            BrowserAuthorization::begin(ENDPOINT, "client", "javascript:alert(1)", "").is_err()
        );
        assert!(
            BrowserAuthorization::begin(ENDPOINT, "client", "https://app.example/r?state=old", "")
                .is_err()
        );
        let mut flow = BrowserAuthorization::begin(
            ENDPOINT,
            "client",
            "https://app.example/login?tenant=one",
            "",
        )
        .expect("fixed redirect query");
        let state = flow
            .pending
            .as_ref()
            .expect("pending authorization")
            .state
            .clone();
        assert!(
            flow.receive(&format!(
                "https://app.example/login?tenant=other&code=a&state={state}"
            ))
            .is_none()
        );
        flow.cancel();
        assert!(
            flow.receive(&format!(
                "https://app.example/login?tenant=one&code=a&state={state}"
            ))
            .is_none()
        );
    }
}
