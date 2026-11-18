//! The stores' encryption key: re-keying the SQLite stores of a session made
//! with a passphrase.

use std::path::{Path, PathBuf};

/// Raw key of the stores. A passphrase costs a 200k-round PBKDF2 per store
/// (4 stores, ~370ms at startup on a phone); a key opens them directly.
pub type StoreKey = [u8; 32];

/// Re-keys every store in `db_path` from `passphrase` to `key`, one thread
/// per store: each runs a slow PBKDF2 one last time.
pub async fn rekey_stores(
    db_path: PathBuf,
    passphrase: String,
    key: StoreKey,
) -> anyhow::Result<()> {
    tokio::task::spawn_blocking(move || {
        std::thread::scope(|scope| {
            let migrations: Vec<_> = matrix_sdk_sqlite_files(&db_path)
                .map(|path| {
                    let passphrase = &passphrase;
                    scope.spawn(move || rekey_store(&path, passphrase, &key))
                })
                .collect();
            migrations
                .into_iter()
                .try_for_each(|m| m.join().map_err(|_| anyhow::anyhow!("re-key panicked"))?)
        })
    })
    .await?
}

/// The databases `sqlite_store` creates in `db_path`.
fn matrix_sdk_sqlite_files(db_path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    [
        "matrix-sdk-state.sqlite3",
        "matrix-sdk-crypto.sqlite3",
        "matrix-sdk-event-cache.sqlite3",
        "matrix-sdk-media.sqlite3",
    ]
    .into_iter()
    .map(|name| db_path.join(name))
}

/// Re-encrypts a store's cipher (`kv` row `cipher`) from the passphrase to `key`.
fn rekey_store(path: &Path, passphrase: &str, key: &StoreKey) -> anyhow::Result<()> {
    use matrix_sdk_store_encryption::StoreCipher;
    use rusqlite::OptionalExtension;

    if !path.exists() {
        return Ok(());
    }
    let conn = rusqlite::Connection::open(path)?;
    let encrypted: Option<Vec<u8>> = conn
        .query_row("SELECT value FROM kv WHERE key = 'cipher'", [], |row| {
            row.get(0)
        })
        .optional()?;
    // No cipher yet: the store creates one with the key.
    let Some(encrypted) = encrypted else {
        return Ok(());
    };
    if StoreCipher::import_with_key(key, &encrypted).is_ok() {
        return Ok(());
    }
    let export = StoreCipher::import(passphrase, &encrypted)?.export_with_key(key)?;
    conn.execute("UPDATE kv SET value = ?1 WHERE key = 'cipher'", (export,))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::SqliteCryptoStore;

    use super::*;

    #[tokio::test]
    async fn rekey_store_moves_a_passphrase_store_to_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let passphrase = "old passphrase";
        let key: StoreKey = [7; 32];
        drop(
            SqliteCryptoStore::open(dir.path(), Some(passphrase))
                .await
                .unwrap(),
        );

        let db = dir.path().join("matrix-sdk-crypto.sqlite3");
        rekey_store(&db, passphrase, &key).unwrap();
        // Idempotent: a second run (after a crash) leaves it keyed.
        rekey_store(&db, passphrase, &key).unwrap();

        assert!(
            SqliteCryptoStore::open_with_key(dir.path(), Some(&key))
                .await
                .is_ok()
        );
        assert!(
            SqliteCryptoStore::open_with_key(dir.path(), Some(&[8; 32]))
                .await
                .is_err()
        );
        assert!(
            SqliteCryptoStore::open(dir.path(), Some(passphrase))
                .await
                .is_err()
        );
    }

    #[test]
    fn rekey_store_skips_missing_stores() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("matrix-sdk-media.sqlite3");
        rekey_store(&missing, "passphrase", &[0; 32]).unwrap();
        assert!(!missing.exists());
    }
}
