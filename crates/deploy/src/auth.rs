pub const TOKEN_VAR: &str = "GOOGLE_OAUTH_ACCESS_TOKEN";

pub fn var(name: &str) -> Option<String> {
    return std::env::var(name).ok().filter(|v| !v.is_empty());
}

pub struct Tokens(pub String);
