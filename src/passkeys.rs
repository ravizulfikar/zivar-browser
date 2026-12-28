//! Passkeys that Zivar keeps itself. `ui/passkeys.js` hands over what a page asks for. The keys are
//! made and used here, so that no page ever gets to see one, and the site always comes from the
//! webview, because a page can make up what it says.

use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::{Host, Url};

use crate::storage::{self, PasskeyRecord};

pub const PAGE_JS: &str = include_str!("ui/passkeys.js");
const LONGEST: usize = 1000;

const PERSON_PRESENT_AND_VERIFIED: u8 = 0x05;
const HAS_KEY: u8 = 0x40;

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    request: u32,
    rp_id: String,
    /// The bytes of the server, in base64url like all others here.
    challenge: String,
    #[serde(flatten)]
    what: What,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum What {
    Create { rp_name: String, user_name: String },
    /// Any passkey of the site will do when `allowed` is empty.
    Get { allowed: Vec<String> },
}

/// What was done, for a message to the person.
#[derive(Debug, PartialEq)]
pub enum Done {
    Created,
    Used,
}

/// Does what a page asks. The script brings the answer to the page, unless the tab shows another
/// site by now. The answer is null when Zivar cannot help.
pub fn answer(keys: &mut Vec<PasskeyRecord>, address: &str, request: &Request) -> (String, Option<(Done, String)>) {
    let site = Site::of(address).filter(|site| site.may_use(&request.rp_id));
    let result = site.as_ref().and_then(|site| match &request.what {
        What::Create { rp_name, user_name } => create(keys, site, request, rp_name, user_name),
        What::Get { allowed } => sign(keys, site, request, allowed),
    });
    let (answer, done) = result.map_or((Value::Null, None), |(answer, done, message)| (answer, Some((done, message))));
    let origin = Url::parse(address).map(|url| url.origin().ascii_serialization()).unwrap_or_default();
    let script = format!(
        "if (location.origin === {} && window.__zvPasskeyAnswer) window.__zvPasskeyAnswer({}, {answer});",
        json!(origin),
        request.request,
    );
    (script, done)
}

struct Site {
    host: String,
    origin: String,
}

impl Site {
    /// Only pages that nobody on the way can change, as the standard wants it.
    fn of(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok()?;
        let is_local = match url.host()? {
            Host::Domain(name) => name == "localhost" || name.ends_with(".localhost"),
            Host::Ipv4(ip) => ip.is_loopback(),
            Host::Ipv6(ip) => ip.is_loopback(),
        };
        let is_safe = url.scheme() == "https" || url.scheme() == "http" && is_local;
        is_safe.then(|| Self {
            host: url.host_str().unwrap_or_default().to_string(),
            origin: url.origin().ascii_serialization(),
        })
    }

    /// A site can use its own passkeys and those of a domain that it belongs to.
    fn may_use(&self, rp_id: &str) -> bool {
        self.host == rp_id
            || rp_id.contains('.') && self.host.strip_suffix(rp_id).is_some_and(|rest| rest.ends_with('.'))
    }

    fn client_data(&self, kind: &str, challenge: &str) -> Vec<u8> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ClientData<'a> {
            r#type: &'a str,
            challenge: &'a str,
            origin: &'a str,
            cross_origin: bool,
        }
        let data = ClientData { r#type: kind, challenge, origin: &self.origin, cross_origin: false };
        serde_json::to_vec(&data).unwrap_or_default()
    }
}

type Answered = (Value, Done, String);

fn encode(bytes: &[u8]) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

fn create(keys: &mut Vec<PasskeyRecord>, site: &Site, request: &Request, rp_name: &str, user_name: &str) -> Option<Answered> {
    let short = |text: &str| text.chars().take(LONGEST).collect::<String>();
    let mut id = [0u8; 32];
    getrandom::fill(&mut id).ok()?;
    let key = new_key()?;
    let point = key.verifying_key().to_sec1_point(false);
    let (x, y) = (point.x()?, point.y()?);

    let mut auth_data = authenticator_data(&request.rp_id, PERSON_PRESENT_AND_VERIFIED | HAS_KEY, 0);
    // The model of the authenticator, which stays unnamed.
    auth_data.extend([0; 16]);
    auth_data.extend((id.len() as u16).to_be_bytes());
    auth_data.extend(id);
    // The public key as a COSE map: {1: 2, 3: -7, -1: 1, -2: x, -3: y}
    auth_data.extend([0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]);
    auth_data.extend_from_slice(x);
    auth_data.extend([0x22, 0x58, 0x20]);
    auth_data.extend_from_slice(y);

    // {"fmt": "none", "attStmt": {}, "authData": ...}. The data is shorter than 256 bytes.
    let mut attestation = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58".to_vec();
    attestation.push(u8::try_from(auth_data.len()).ok()?);
    attestation.extend_from_slice(&auth_data);

    let public = json!({ "kty": "EC", "crv": "P-256", "x": encode(x), "y": encode(y) });
    let mut private = public.clone();
    private["d"] = json!(encode(&key.to_bytes()));
    let record = PasskeyRecord {
        id: keys.iter().map(|key| key.id).max().unwrap_or(0) + 1,
        rp_id: request.rp_id.clone(),
        rp_name: short(rp_name),
        user_name: short(user_name),
        credential_id: encode(&id),
        public_key_jwk: public.to_string(),
        private_key_jwk: private.to_string(),
        sign_count: 0,
        created_at: storage::now_secs(),
    };
    let answer = json!({
        "id": record.credential_id,
        "clientData": encode(&site.client_data("webauthn.create", &request.challenge)),
        "attestation": encode(&attestation),
        "authData": encode(&auth_data),
    });
    let message = format!("Passkey saved for {} ({})", record.rp_id, record.user_name);
    keys.insert(0, record);
    Some((answer, Done::Created, message))
}

fn sign(keys: &mut [PasskeyRecord], site: &Site, request: &Request, allowed: &[String]) -> Option<Answered> {
    let record = keys
        .iter_mut()
        .find(|key| key.rp_id == request.rp_id && (allowed.is_empty() || allowed.contains(&key.credential_id)))?;
    let key = stored_key(record)?;
    let count = record.sign_count + 1;
    let auth_data = authenticator_data(&record.rp_id, PERSON_PRESENT_AND_VERIFIED, count);
    let client_data = site.client_data("webauthn.get", &request.challenge);
    let signature: Signature = key.sign(&[&auth_data[..], &Sha256::digest(&client_data)].concat());
    record.sign_count = count;
    let answer = json!({
        "id": record.credential_id,
        "clientData": encode(&client_data),
        "authData": encode(&auth_data),
        "signature": encode(signature.to_der().as_bytes()),
        "userName": record.user_name,
    });
    let message = format!("Authenticated with Passkey: {} ({})", record.rp_id, record.user_name);
    Some((answer, Done::Used, message))
}

fn authenticator_data(rp_id: &str, flags: u8, count: u32) -> Vec<u8> {
    let mut data = Sha256::digest(rp_id.as_bytes()).to_vec();
    data.push(flags);
    data.extend(count.to_be_bytes());
    data
}

fn new_key() -> Option<SigningKey> {
    // Nearly every 32 bytes are a valid key, so one more try is already very unlikely.
    (0..4).find_map(|_| {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).ok()?;
        SigningKey::from_slice(&secret).ok()
    })
}

fn stored_key(record: &PasskeyRecord) -> Option<SigningKey> {
    let jwk: Value = serde_json::from_str(&record.private_key_jwk).ok()?;
    SigningKey::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(jwk["d"].as_str()?).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{VerifyingKey, signature::Verifier};

    fn request(value: Value) -> Request {
        serde_json::from_value(value).unwrap()
    }

    fn create_for(keys: &mut Vec<PasskeyRecord>, address: &str, rp_id: &str) -> (String, Option<(Done, String)>) {
        let asked = json!({ "op": "create", "request": 1, "rp_id": rp_id, "rp_name": "Contoh", "user_name": "budi", "challenge": "AAEC" });
        answer(keys, address, &request(asked))
    }

    fn get_for(keys: &mut Vec<PasskeyRecord>, address: &str, rp_id: &str, allowed: &[&str]) -> Option<Value> {
        let asked = json!({ "op": "get", "request": 2, "rp_id": rp_id, "allowed": allowed, "challenge": "AwQF" });
        let (script, done) = answer(keys, address, &request(asked));
        let answer = script.split_once("Answer(2, ").unwrap().1.trim_end_matches(");");
        done.map(|_| serde_json::from_str(answer).unwrap())
    }

    fn bytes(value: &Value) -> Vec<u8> {
        BASE64_URL_SAFE_NO_PAD.decode(value.as_str().unwrap()).unwrap()
    }

    #[test]
    fn a_page_gets_a_signature_but_never_the_key() {
        let mut keys = Vec::new();
        let (script, done) = create_for(&mut keys, "https://contoh.id/daftar", "contoh.id");
        assert_eq!(done.unwrap().0, Done::Created);
        let secret: Value = serde_json::from_str(&keys[0].private_key_jwk).unwrap();
        assert!(!script.contains(secret["d"].as_str().unwrap()) && !script.contains("\"d\""));

        let signed = get_for(&mut keys, "https://contoh.id/masuk", "contoh.id", &[]).unwrap();
        assert!(!signed.to_string().contains(secret["d"].as_str().unwrap()));
        assert_eq!(keys[0].sign_count, 1);
        let public = [&[4u8][..], &bytes(&secret["x"]), &bytes(&secret["y"])].concat();
        let message = [bytes(&signed["authData"]), Sha256::digest(bytes(&signed["clientData"])).to_vec()].concat();
        let signature = Signature::from_der(&bytes(&signed["signature"])).unwrap();
        VerifyingKey::from_sec1_bytes(&public).unwrap().verify(&message, &signature).unwrap();
        let client: Value = serde_json::from_slice(&bytes(&signed["clientData"])).unwrap();
        assert_eq!(client, json!({ "type": "webauthn.get", "challenge": "AwQF", "origin": "https://contoh.id", "crossOrigin": false }));
    }

    #[test]
    fn the_new_key_is_in_what_the_server_gets() {
        let mut keys = Vec::new();
        let (script, _) = create_for(&mut keys, "https://contoh.id/", "contoh.id");
        let made: Value = serde_json::from_str(script.split_once("Answer(1, ").unwrap().1.trim_end_matches(");")).unwrap();
        let (data, whole) = (bytes(&made["authData"]), bytes(&made["attestation"]));
        assert_eq!((data.len(), data[32]), (164, 0x45));
        assert_eq!(data[55..87], bytes(&made["id"])[..]);
        assert!(whole.ends_with(&data) && whole[whole.len() - 165] == 164);
    }

    #[test]
    fn other_sites_get_nothing() {
        let mut keys = Vec::new();
        create_for(&mut keys, "https://contoh.id/", "contoh.id");
        let id = keys[0].credential_id.clone();
        assert!(get_for(&mut keys, "https://masuk.contoh.id/", "contoh.id", &[&id]).is_some());
        for address in ["https://jahat.id/", "https://jahatcontoh.id/", "https://contoh.id.jahat.id/", "http://contoh.id/", "about:blank", ""] {
            assert!(get_for(&mut keys, address, "contoh.id", &[]).is_none(), "{address}");
        }
        assert!(get_for(&mut keys, "https://contoh.id/", "contoh.id", &["lain"]).is_none());
        assert!(create_for(&mut keys, "https://jahat.id/", "contoh.id").1.is_none());
        assert!(create_for(&mut keys, "https://contoh.id/", "id").1.is_none());
        assert_eq!(keys.len(), 1);
    }

    #[test]
    fn keys_from_earlier_versions_still_sign() {
        // As WebCrypto wrote them.
        let jwk = r#"{"crv":"P-256","d":"870MB6gfuTJ4HtUnUvYMyJpr5eUZNP4Bk43bVdj3eAE","ext":true,"key_ops":["sign"],"kty":"EC","x":"MKBCTNIcKUSDii11ySs3526iDZ8AiTo7Tu6KPAqv7D4","y":"4Etl6SRW2YiLUrN5vfvVHuhp7x8PxltmWWlbbM4IFyM"}"#;
        let mut keys = Vec::new();
        create_for(&mut keys, "https://contoh.id/", "contoh.id");
        keys[0].private_key_jwk = jwk.to_string();
        let key = stored_key(&keys[0]).unwrap();
        assert_eq!(encode(key.verifying_key().to_sec1_point(false).x().unwrap()), "MKBCTNIcKUSDii11ySs3526iDZ8AiTo7Tu6KPAqv7D4");
        assert!(get_for(&mut keys, "https://contoh.id/", "contoh.id", &[]).is_some());
    }
}
