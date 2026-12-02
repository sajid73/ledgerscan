use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(thiserror::Error, Debug)]
pub enum SecretError {
    #[error("Could not access the saved API keys: {0}")]
    Store(String),
}

/// Where API key secrets live. Windows uses Credential Manager; tests use a file.
/// Key numbers, labels and states are in the database; only the secret text is here.
pub trait SecretStore: Send + Sync {
    fn get(&self, key_number: i64) -> Result<Option<String>, SecretError>;
    fn set(&self, key_number: i64, secret: &str) -> Result<(), SecretError>;
    fn delete(&self, key_number: i64) -> Result<(), SecretError>;
}

/// Plain JSON file. Not encrypted: for tests and for machines without a credential store.
pub struct FileSecretStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileSecretStore {
    pub fn new(path: impl Into<PathBuf>) -> FileSecretStore {
        FileSecretStore { path: path.into(), lock: Mutex::new(()) }
    }

    fn read(&self) -> Result<BTreeMap<String, String>, SecretError> {
        match std::fs::read_to_string(&self.path) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| SecretError::Store(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(SecretError::Store(e.to_string())),
        }
    }

    fn write(&self, m: &BTreeMap<String, String>) -> Result<(), SecretError> {
        if let Some(p) = self.path.parent() {
            std::fs::create_dir_all(p).map_err(|e| SecretError::Store(e.to_string()))?;
        }
        std::fs::write(&self.path, serde_json::to_string_pretty(m).unwrap()).map_err(|e| SecretError::Store(e.to_string()))
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, n: i64) -> Result<Option<String>, SecretError> {
        let _g = self.lock.lock().unwrap();
        Ok(self.read()?.get(&n.to_string()).cloned())
    }
    fn set(&self, n: i64, secret: &str) -> Result<(), SecretError> {
        let _g = self.lock.lock().unwrap();
        let mut m = self.read()?;
        m.insert(n.to_string(), secret.to_string());
        self.write(&m)
    }
    fn delete(&self, n: i64) -> Result<(), SecretError> {
        let _g = self.lock.lock().unwrap();
        let mut m = self.read()?;
        m.remove(&n.to_string());
        self.write(&m)
    }
}

/// Windows Credential Manager. Compiled on Windows only; not exercised in the Linux build sandbox.
#[cfg(windows)]
pub struct WindowsSecretStore;

#[cfg(windows)]
impl WindowsSecretStore {
    fn entry(n: i64) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new("regscan-register-scanner", &format!("api-key-{n}")).map_err(|e| SecretError::Store(e.to_string()))
    }
}

#[cfg(windows)]
impl SecretStore for WindowsSecretStore {
    fn get(&self, n: i64) -> Result<Option<String>, SecretError> {
        match Self::entry(n)?.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(SecretError::Store(e.to_string())),
        }
    }
    fn set(&self, n: i64, secret: &str) -> Result<(), SecretError> {
        Self::entry(n)?.set_password(secret).map_err(|e| SecretError::Store(e.to_string()))
    }
    fn delete(&self, n: i64) -> Result<(), SecretError> {
        match Self::entry(n)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(SecretError::Store(e.to_string())),
        }
    }
}
