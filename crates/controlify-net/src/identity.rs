//! Long-lived device identity: an X25519 static key pair.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use blake2::{Blake2s256, Digest};

use crate::secure::noise_builder;

#[derive(Clone)]
pub struct Identity {
    private: [u8; 32],
    public: [u8; 32],
}

impl Identity {
    pub fn generate() -> Identity {
        let keypair = noise_builder()
            .generate_keypair()
            .expect("snow default resolver provides X25519 and an RNG");
        let mut private = [0u8; 32];
        private.copy_from_slice(&keypair.private);
        Identity::from_private(private)
    }

    pub fn from_private(bytes: [u8; 32]) -> Identity {
        let secret = x25519_dalek::StaticSecret::from(bytes);
        let public = x25519_dalek::PublicKey::from(&secret).to_bytes();
        Identity {
            private: bytes,
            public,
        }
    }

    pub fn private_bytes(&self) -> [u8; 32] {
        self.private
    }

    pub fn public(&self) -> [u8; 32] {
        self.public
    }

    /// Loads the private key from `path`. A missing or damaged key file is
    /// replaced by a new identity (mode 0600 on Unix); peers then see a new device.
    pub fn load_or_create(path: &Path) -> io::Result<Identity> {
        match fs::read(path) {
            Ok(bytes) => {
                if let Ok(private) = <[u8; 32]>::try_from(bytes) {
                    return Ok(Identity::from_private(private));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let id = Identity::generate();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        // Write aside and rename, so a crash never leaves a half-written key.
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        // A stale temp file from a crash would block create_new or keep its mode.
        let _ = fs::remove_file(&tmp);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(&id.private)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(id)
    }
}

/// Short, stable device ID: first 40 bits of BLAKE2s-256(public key) as
/// 8 Crockford base32 characters. The app displays it as `XXXX-XXXX`.
pub fn device_id(public: &[u8; 32]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let bits = Blake2s256::digest(public)[..5]
        .iter()
        .fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
    (0..8)
        .map(|i| char::from(ALPHABET[((bits >> (35 - 5 * i)) & 31) as usize]))
        .collect()
}
