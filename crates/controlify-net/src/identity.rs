//! Long-lived device identity: an X25519 static key pair.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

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

    /// Loads the private key from `path`, creating it (mode 0600 on Unix) if missing.
    pub fn load_or_create(path: &Path) -> io::Result<Identity> {
        match fs::read(path) {
            Ok(bytes) => {
                let private: [u8; 32] = bytes.try_into().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "identity key must be 32 bytes")
                })?;
                Ok(Identity::from_private(private))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let id = Identity::generate();
                if let Some(dir) = path.parent() {
                    fs::create_dir_all(dir)?;
                }
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                options.open(path)?.write_all(&id.private)?;
                Ok(id)
            }
            Err(e) => Err(e),
        }
    }
}

/// Short, stable device ID: first 5 bytes of BLAKE2s-256(public key) as hex.
pub fn device_id(public: &[u8; 32]) -> String {
    Blake2s256::digest(public)[..5]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
