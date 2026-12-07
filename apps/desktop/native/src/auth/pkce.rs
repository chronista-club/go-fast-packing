//! PKCE (RFC 7636) と state (CSRF) の生成。
//!
//! - `code_verifier`: 高エントロピー乱数を base64url(no-pad) 化した 43 文字。
//! - `code_challenge`: `BASE64URL-NoPad(SHA256(verifier))`。method は S256 固定。
//! - `state`: 認可リクエストと callback を紐づける CSRF トークン (PKCE とは別軸)。
//!
//! 認可コードを傍受されても verifier 無しでは token 交換できない。secret を持てない
//! native public client で認可コードフローを安全に使うための土台。

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// PKCE の verifier / challenge ペア。challenge のみをブラウザ (認可リクエスト) に、
/// verifier は token 交換まで手元に秘匿する。
#[derive(Debug, Clone)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    /// 32 バイト乱数から S256 の verifier / challenge を生成する。
    pub fn generate() -> Self {
        let verifier = random_token(32);
        let challenge = challenge_of(&verifier);
        Self {
            verifier,
            challenge,
        }
    }
}

/// verifier から S256 challenge を計算する (RFC 7636 §4.2)。
pub fn challenge_of(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// CSRF 用 state トークン (32 バイト乱数の base64url)。
pub fn generate_state() -> String {
    random_token(32)
}

/// `n` バイトの CSPRNG 乱数を base64url(no-pad) 文字列にする。
/// 32 バイト → 43 文字で、RFC 7636 の verifier 長 (43〜128) を満たす。
fn random_token(n: usize) -> String {
    // getrandom は OS の CSPRNG を直接叩く。失敗は事実上起こらず、
    // 起きた場合は乱数が得られない = 安全に継続できないので panic させる。
    let mut bytes = vec![0u8; n];
    getrandom::fill(&mut bytes).expect("OS CSPRNG (getrandom) failed");
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 7636 Appendix B の既知ベクタで S256 計算を固定検証する。
    #[test]
    fn s256_matches_rfc7636_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(challenge_of(verifier), expected);
    }

    #[test]
    fn generated_verifier_meets_length_and_charset() {
        let pkce = Pkce::generate();
        // 32 バイト base64url(no-pad) = 43 文字。RFC 7636 の下限 43 を満たす。
        assert_eq!(pkce.verifier.len(), 43);
        // base64url の許容文字のみ (padding '=' や '+' '/' を含まない)。
        assert!(
            pkce.verifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        // 生成した verifier と challenge の対応が S256 で整合する。
        assert_eq!(challenge_of(&pkce.verifier), pkce.challenge);
    }

    #[test]
    fn tokens_are_unique_per_call() {
        let a = Pkce::generate();
        let b = Pkce::generate();
        assert_ne!(a.verifier, b.verifier);
        assert_ne!(generate_state(), generate_state());
    }
}
