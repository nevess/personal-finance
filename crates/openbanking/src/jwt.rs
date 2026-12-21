//! The application's token: a short-lived RS256 JWT, made for each request.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use ring::rand::SystemRandom;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::pem::PemObject;

use crate::{Error, Result};

const TTL_SECONDS: i64 = 300;

pub struct Signer {
    application_id: String,
    key: RsaKeyPair,
}

impl Signer {
    /// `pem`: the RSA private key of the application (PKCS#1 or PKCS#8).
    pub fn new(application_id: &str, pem: &[u8]) -> Result<Self> {
        let der = PrivateKeyDer::from_pem_slice(pem)
            .map_err(|_| Error::Key("the private key file is not an unencrypted PEM private key".into()))?;
        let key = match &der {
            PrivateKeyDer::Pkcs1(k) => RsaKeyPair::from_der(k.secret_pkcs1_der()),
            PrivateKeyDer::Pkcs8(k) => RsaKeyPair::from_pkcs8(k.secret_pkcs8_der()),
            _ => return Err(Error::Key("the private key is not an RSA key".into())),
        }
        .map_err(|e| Error::Key(format!("the private key can't be used (RSA, 2048 to 4096 bits): {e}")))?;
        Ok(Self { application_id: application_id.trim().to_owned(), key })
    }

    pub(crate) fn token(&self, now: DateTime<Utc>) -> Result<String> {
        let header = serde_json::json!({ "typ": "JWT", "alg": "RS256", "kid": self.application_id });
        let claims = serde_json::json!({
            "iss": "enablebanking.com",
            "aud": "api.enablebanking.com",
            "iat": now.timestamp(),
            "exp": now.timestamp() + TTL_SECONDS,
        });
        let encode = |v: &serde_json::Value| URL_SAFE_NO_PAD.encode(v.to_string());
        let signed = format!("{}.{}", encode(&header), encode(&claims));
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), signed.as_bytes(), &mut signature)
            .map_err(|_| Error::Key("signing with the private key failed".into()))?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

#[cfg(test)]
mod tests {
    use ring::signature::{RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};

    use super::*;

    const KEY: &[u8] = include_bytes!("../tests/data/test-only-key.pem");

    #[test]
    fn makes_a_valid_token() {
        let signer = Signer::new(" app-id ", KEY).unwrap();
        let token = signer.token(DateTime::from_timestamp(1_800_000_000, 0).unwrap()).unwrap();
        let (signed, signature) = token.rsplit_once('.').unwrap();
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, signer.key.public().as_ref())
            .verify(signed.as_bytes(), &URL_SAFE_NO_PAD.decode(signature).unwrap())
            .unwrap();
        let (header, claims) = signed.split_once('.').unwrap();
        let json = |part: &str| -> serde_json::Value {
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
        };
        assert_eq!(json(header)["kid"], "app-id");
        assert_eq!(json(claims)["exp"], 1_800_000_300);
    }

    #[test]
    fn rejects_other_files() {
        assert!(matches!(Signer::new("x", b"hello"), Err(Error::Key(_))));
    }
}
