pub const TOKEN_VAR: &str = "GOOGLE_OAUTH_ACCESS_TOKEN";

pub struct Tokens(pub String);

pub fn var(name: &str) -> Option<String> {
    return std::env::var(name).ok().filter(|v| !v.is_empty());
}
