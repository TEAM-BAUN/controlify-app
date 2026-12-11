//! Where the device identity lives: the OS keyring, with a 0600 key file as
//! fallback when the keyring is unusable.

use std::io;
use std::path::Path;

use controlify_net::identity::Identity;

const SERVICE: &str = "com.controlify.app";
const USER: &str = "identity";

#[derive(Debug)]
pub enum StoreError {
    Unavailable(String),
}

pub trait SecretStore {
    /// `Ok(None)` means nothing stored yet; `Err` means the store cannot be used.
    fn get(&self) -> Result<Option<Vec<u8>>, StoreError>;
    fn set(&self, secret: &[u8]) -> Result<(), StoreError>;
}

/// OS keyring entry. A default store must be selected first
/// (`keyring::use_native_store`).
pub struct KeyringStore {
    user: &'static str,
}

impl KeyringStore {
    pub fn new() -> KeyringStore {
        KeyringStore { user: USER }
    }

    /// Other entry name, for tests that must not touch the real identity.
    pub fn with_user(user: &'static str) -> KeyringStore {
        KeyringStore { user }
    }

    fn entry(&self) -> Result<keyring::Entry, StoreError> {
        keyring::Entry::new(SERVICE, self.user).map_err(unavailable)
    }
}

impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

fn unavailable(e: keyring::Error) -> StoreError {
    StoreError::Unavailable(e.to_string())
}

impl SecretStore for KeyringStore {
    fn get(&self) -> Result<Option<Vec<u8>>, StoreError> {
        match self.entry()?.get_secret() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(unavailable(e)),
        }
    }

    fn set(&self, secret: &[u8]) -> Result<(), StoreError> {
        self.entry()?.set_secret(secret).map_err(unavailable)
    }
}

/// A key file, once present, always wins; the keyring is never consulted again.
pub fn load_identity(store: &dyn SecretStore, key_file: &Path) -> io::Result<Identity> {
    if key_file.exists() {
        return Identity::load_or_create(key_file);
    }
    match store.get() {
        Ok(Some(secret)) => {
            if let Ok(private) = <[u8; 32]>::try_from(secret) {
                return Ok(Identity::from_private(private));
            }
            log::warn!("keyring secret has wrong length, replacing it");
        }
        Ok(None) => {}
        Err(e) => {
            log::warn!("keyring unavailable, using key file: {e:?}");
            return Identity::load_or_create(key_file);
        }
    }
    let id = Identity::generate();
    match store.set(&id.private_bytes()) {
        Ok(()) => Ok(id),
        Err(e) => {
            log::warn!("keyring write failed, using key file: {e:?}");
            Identity::load_or_create(key_file)
        }
    }
}
