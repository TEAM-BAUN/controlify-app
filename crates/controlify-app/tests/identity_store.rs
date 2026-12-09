use std::cell::RefCell;
use std::fs;

use controlify_app::identity_store::{SecretStore, StoreError, load_identity};
use controlify_net::identity::Identity;

#[derive(Default)]
struct FakeStore {
    secret: RefCell<Option<Vec<u8>>>,
    fail_get: bool,
    fail_set: bool,
}

impl SecretStore for FakeStore {
    fn get(&self) -> Result<Option<Vec<u8>>, StoreError> {
        if self.fail_get {
            return Err(StoreError::Unavailable("get".into()));
        }
        Ok(self.secret.borrow().clone())
    }
    fn set(&self, secret: &[u8]) -> Result<(), StoreError> {
        if self.fail_set {
            return Err(StoreError::Unavailable("set".into()));
        }
        *self.secret.borrow_mut() = Some(secret.to_vec());
        Ok(())
    }
}

#[test]
fn file_wins_when_present() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let from_file = Identity::load_or_create(&path).unwrap();
    let store = FakeStore::default();
    *store.secret.borrow_mut() = Some(Identity::generate().private_bytes().to_vec());
    let id = load_identity(&store, &path).unwrap();
    assert_eq!(id.public(), from_file.public());
}

#[test]
fn keyring_hit_is_used() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let stored = Identity::generate();
    let store = FakeStore::default();
    *store.secret.borrow_mut() = Some(stored.private_bytes().to_vec());
    let id = load_identity(&store, &path).unwrap();
    assert_eq!(id.public(), stored.public());
    assert!(!path.exists());
}

#[test]
fn first_run_stores_in_keyring() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let store = FakeStore::default();
    let id = load_identity(&store, &path).unwrap();
    assert_eq!(
        store.secret.borrow().as_deref(),
        Some(&id.private_bytes()[..])
    );
    assert!(!path.exists());
}

#[test]
fn keyring_set_failure_falls_back_to_file_0600() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let store = FakeStore {
        fail_set: true,
        ..Default::default()
    };
    let id = load_identity(&store, &path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), id.private_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn keyring_unavailable_uses_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let store = FakeStore {
        fail_get: true,
        ..Default::default()
    };
    let id = load_identity(&store, &path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), id.private_bytes());
}

#[test]
fn wrong_length_secret_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let store = FakeStore::default();
    *store.secret.borrow_mut() = Some(vec![1, 2, 3]);
    let id = load_identity(&store, &path).unwrap();
    assert_eq!(
        store.secret.borrow().as_deref(),
        Some(&id.private_bytes()[..])
    );
}

#[test]
fn identity_is_stable_across_loads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("key");
    let store = FakeStore::default();
    let a = load_identity(&store, &path).unwrap();
    let b = load_identity(&store, &path).unwrap();
    assert_eq!(a.public(), b.public());
}

#[test]
#[ignore = "touches the real OS keyring"]
fn real_keyring_round_trip() {
    use controlify_app::identity_store::KeyringStore;
    let _ = keyring::use_native_store(cfg!(target_os = "linux"));
    let store = KeyringStore::with_user("identity-test");
    let secret = [7u8; 32];
    store.set(&secret).unwrap();
    assert_eq!(store.get().unwrap().as_deref(), Some(&secret[..]));
    keyring::Entry::new("com.controlify.app", "identity-test")
        .unwrap()
        .delete_credential()
        .unwrap();
    assert_eq!(store.get().unwrap(), None);
}
