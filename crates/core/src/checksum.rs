//! Streaming cryptographic file integrity verification (SHA-256 and BLAKE3).

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::config::{ChecksumAlgorithm, ExpectedChecksum};
use crate::error::{Result, VayulynError};

const HASH_BUFFER_SIZE: usize = 256 * 1024;

/// Computes the lowercase hexadecimal digest of `path` using streaming reads.
pub async fn compute_file_checksum(
    path: impl AsRef<Path>,
    algorithm: ChecksumAlgorithm,
) -> Result<String> {
    let owned_path = path.as_ref().to_path_buf();
    tokio::task::spawn_blocking(move || compute_file_checksum_sync(&owned_path, algorithm))
        .await
        .map_err(|err| VayulynError::Io(std::io::Error::other(err)))?
}

/// Synchronous streaming checksum helper suitable for blocking I/O pools.
pub fn compute_file_checksum_sync(path: &Path, algorithm: ChecksumAlgorithm) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(HASH_BUFFER_SIZE, file);
    let mut buf = vec![0u8; HASH_BUFFER_SIZE];

    match algorithm {
        ChecksumAlgorithm::Sha256 => {
            let mut hasher = Sha256::new();
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            Ok(hex::encode(hasher.finalize()))
        }
        ChecksumAlgorithm::Blake3 => {
            let mut hasher = blake3::Hasher::new();
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            Ok(hasher.finalize().to_hex().to_string())
        }
    }
}

/// Verifies that `path` matches `expected`, returning the computed lowercase hex digest.
pub async fn verify_file_checksum(
    path: impl AsRef<Path>,
    expected: &ExpectedChecksum,
) -> Result<String> {
    let actual = compute_file_checksum(path, expected.algorithm).await?;
    let expected_norm = expected.hex_digest.trim().to_ascii_lowercase();
    if actual != expected_norm {
        return Err(VayulynError::ChecksumMismatch {
            algorithm: expected.algorithm.to_string(),
            expected: expected_norm,
            actual,
        });
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn verifies_sha256_and_blake3() {
        let dir = std::env::temp_dir().join(format!("vayulyn-hash-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let file_path = dir.join("sample.bin");
        std::fs::write(&file_path, b"vayulyn-integrity-check").expect("write temp file");

        let sha = compute_file_checksum(&file_path, ChecksumAlgorithm::Sha256)
            .await
            .expect("sha256 should succeed");
        let b3 = compute_file_checksum(&file_path, ChecksumAlgorithm::Blake3)
            .await
            .expect("blake3 should succeed");

        assert_eq!(sha.len(), 64);
        assert_eq!(b3.len(), 64);

        let ok = verify_file_checksum(
            &file_path,
            &ExpectedChecksum {
                algorithm: ChecksumAlgorithm::Sha256,
                hex_digest: sha.to_uppercase(),
            },
        )
        .await;
        assert!(ok.is_ok());

        let bad = verify_file_checksum(
            &file_path,
            &ExpectedChecksum {
                algorithm: ChecksumAlgorithm::Blake3,
                hex_digest: "0".repeat(64),
            },
        )
        .await;
        assert!(matches!(bad, Err(VayulynError::ChecksumMismatch { .. })));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
