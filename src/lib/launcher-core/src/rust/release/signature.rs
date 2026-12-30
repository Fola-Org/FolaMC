//! Horizon's signed checksum list: `SHA256SUMS` and its Ed25519 signatures.

use anyhow::{bail, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};

/// Horizon's release keys (its crates/horizon-release-sign/release-keys.txt).
pub(crate) const RELEASE_KEYS: [&str; 2] = [
    "MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw=",
    "m++JJAsVOqwwVfOArWR4yvwctB7mxJbeapvFs2ZcUfw=",
];

fn verifying_key(key: &str) -> Option<VerifyingKey> {
    let bytes: [u8; 32] = STANDARD.decode(key).ok()?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

/// Is `text` a release key, in the format of [`RELEASE_KEYS`]?
pub(crate) fn is_key(text: &str) -> bool {
    verifying_key(text).is_some()
}

/// Is `sums` signed for `tag`? `signatures` holds one base64 signature per
/// line; one line by one of `keys` is enough.
pub(crate) fn is_signed(sums: &[u8], signatures: &[u8], tag: &str, keys: &[String]) -> bool {
    let message = [format!("horizon release {tag}\n").as_bytes(), sums].concat();
    let keys: Vec<VerifyingKey> = keys.iter().filter_map(|key| verifying_key(key)).collect();
    String::from_utf8_lossy(signatures)
        .lines()
        .filter_map(|line| STANDARD.decode(line.trim()).ok())
        .filter_map(|bytes| Signature::from_slice(&bytes).ok())
        .any(|signature| {
            keys.iter()
                .any(|key| key.verify_strict(&message, &signature).is_ok())
        })
}

/// The SHA-256 `sums` (`sha256sum`'s format) lists for `file`.
pub(super) fn listed_sha256(sums: &[u8], file: &str) -> Result<String> {
    let text = String::from_utf8_lossy(sums);
    let mut listed = text.lines().filter_map(|line| {
        let (hash, name) = line.split_once(' ')?;
        let name = name.strip_prefix([' ', '*']).unwrap_or(name);
        (name.trim_end() == file).then_some(hash)
    });
    match (listed.next(), listed.next()) {
        (Some(hash), None) => Ok(super::fetch::hex_checksum(hash, 64)?.to_ascii_lowercase()),
        (None, _) => bail!("Horizon's checksum list does not name {file}"),
        _ => bail!("Horizon's checksum list names {file} twice"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    // The published files of Nightly 2026-12-25 · 0342a42.
    const SUMS: &[u8] = b"\
d600805a7e133143c9d6d2a4bc5500d52d57b7577109e16599db30e4a4c51881  horizon-linux-x86_64.tar.gz
da176bd758bb23ab98f0ee618d945e0b289ab46a165ac8c68496eddc29dc2fca  horizon-windows-x64.zip
45295602ff24de8f840841bb8d4fa9a7f126ace991ad85fa00e8c956d13b2d40  horizon-windows-arm64.zip
13a2d74d162e258151f1858c46cea5ce03ebf182eb49162034fc609cfe7a90a4  horizon-linux-musl-x86_64.tar.gz
cb082c68038f3c1d566d8481ade173c0715fd445e1b8605fe4e0925a6ff2a6f1  horizon-macos-arm64.zip
2781c1ce4b571b60900363e350652a3a43d4efcf6452f747d81f724e160a7cf5  horizon-macos-x64.zip
63b2e36ceeda43954df45f84869125351e05c8f7d49c874458b1c8298449fc21  horizon-server-linux-x86_64.tar.gz
f56ea87de69bb06663eac2fcfaa8b4e39de075576ea64b36389deee670d128e9  horizon-source.tar.gz
71eecbca0599a1aa042d04e66567a86277bc8ac87f4be35560a899c335634a47  sdk.json
";
    const CHANNEL_SIGNATURE: &[u8] =
        b"n1pnUYt+x3bPFXfWgW0lp3iv9zhA3AgBmZZQ1XnOyO8WNaBNnwEUdoFgVkC4UwgesA6rgcISpxSCTW5vNcDaBA==\n";
    const VERSION_SIGNATURE: &[u8] =
        b"THR5M+KpnplhK73va8/2HfLi0YPlq5lXsVDKQM+VLPEUqp7gQytGsrzi8rBCAYOYpsCsEepRFc130svtMT9TDg==\n";

    fn horizon_keys() -> Vec<String> {
        RELEASE_KEYS.map(String::from).to_vec()
    }

    #[test]
    fn a_published_nightly_is_signed_for_its_channel_and_its_version() {
        let keys = horizon_keys();

        assert!(is_signed(SUMS, CHANNEL_SIGNATURE, "nightly", &keys));
        assert!(is_signed(
            SUMS,
            VERSION_SIGNATURE,
            "nightly-2026-12-25-0342a42",
            &keys
        ));
    }

    #[test]
    fn another_tag_is_refused() {
        let keys = horizon_keys();

        assert!(!is_signed(SUMS, CHANNEL_SIGNATURE, "nightly-2026-12-25", &keys));
        assert!(!is_signed(
            SUMS,
            VERSION_SIGNATURE,
            "nightly-2026-12-24-ee172b7",
            &keys
        ));
    }

    #[test]
    fn changed_sums_are_refused() {
        let mut sums = SUMS.to_vec();
        sums[0] = b'e';

        assert!(!is_signed(&sums, CHANNEL_SIGNATURE, "nightly", &horizon_keys()));
    }

    #[test]
    fn another_key_and_broken_signatures_are_refused() {
        let own = SigningKey::from_bytes(&[7; 32]);
        let message = [b"horizon release nightly\n".as_slice(), SUMS].concat();
        let signature = STANDARD.encode(own.sign(&message).to_bytes());

        assert!(!is_signed(SUMS, signature.as_bytes(), "nightly", &horizon_keys()));
        assert!(!is_signed(SUMS, b"", "nightly", &horizon_keys()));
        assert!(!is_signed(SUMS, b"not base64\nAAAA\n", "nightly", &horizon_keys()));
        let own_key = vec![STANDARD.encode(own.verifying_key().to_bytes())];
        assert!(is_signed(SUMS, signature.as_bytes(), "nightly", &own_key));
    }

    #[test]
    fn a_second_line_by_a_known_key_is_enough() {
        let lines = [b"AAAA\n".as_slice(), CHANNEL_SIGNATURE].concat();

        assert!(is_signed(SUMS, &lines, "nightly", &horizon_keys()));
    }

    #[test]
    fn the_list_gives_exactly_one_checksum_per_file() {
        assert_eq!(
            listed_sha256(SUMS, "horizon-windows-x64.zip").unwrap(),
            "da176bd758bb23ab98f0ee618d945e0b289ab46a165ac8c68496eddc29dc2fca"
        );
        assert!(listed_sha256(SUMS, "windows-x64.zip").is_err());
        assert!(listed_sha256(&[SUMS, SUMS].concat(), "sdk.json").is_err());
        assert!(listed_sha256(b"12ab  sdk.json\n", "sdk.json").is_err());
    }
}
