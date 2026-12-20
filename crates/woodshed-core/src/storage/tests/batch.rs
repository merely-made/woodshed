use super::*;

#[test]
fn session_batch_lands_with_its_records_and_respects_refusal() {
    let inner = muniment::MemoryBackend::default();
    let store = SessionStore::new(inner.clone());
    store
        .try_save_batch(
            "with records",
            vec![muniment::WriteOp::Put {
                key: "hocket/x/manifest.cbor".into(),
                value: b"bundle".to_vec(),
            }],
        )
        .unwrap();
    assert_eq!(
        pollster::block_on(inner.get("hocket/x/manifest.cbor"))
            .unwrap()
            .unwrap(),
        b"bundle"
    );
    assert_eq!(
        pollster::block_on(inner.get(SESSION_SLOT))
            .unwrap()
            .unwrap(),
        b"with records"
    );
    assert!(store.save_problem().is_none());
    store.refuse_writes("quarantined");
    assert!(
        store
            .try_save_batch(
                "refused",
                vec![muniment::WriteOp::Delete {
                    key: "hocket/x/manifest.cbor".into()
                }]
            )
            .is_err()
    );
    assert!(
        pollster::block_on(inner.get("hocket/x/manifest.cbor"))
            .unwrap()
            .is_some()
    );
}

struct RecordingBackend {
    inner: muniment::MemoryBackend,
    order: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl muniment::Backend for RecordingBackend {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(key).await
    }
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.inner.put(key, bytes).await
    }
    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.inner.delete(key).await
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(prefix).await
    }
    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        self.inner.scan(start, end).await
    }
    async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
        self.order
            .lock()
            .unwrap()
            .extend(ops.iter().map(|op| match op {
                WriteOp::Put { key, .. } => format!("put {key}"),
                WriteOp::Delete { key } => format!("delete {key}"),
            }));
        self.inner.apply(ops).await
    }
}

#[test]
fn session_batch_puts_records_then_session_then_deletes() {
    let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let store = SessionStore::new(RecordingBackend {
        inner: Default::default(),
        order: order.clone(),
    });
    let put = |key: &str| WriteOp::Put {
        key: key.into(),
        value: b"x".to_vec(),
    };
    store
        .try_save_batch(
            "s",
            vec![
                WriteOp::Delete { key: "old".into() },
                put("media"),
                put("manifest"),
            ],
        )
        .unwrap();
    assert_eq!(
        *order.lock().unwrap(),
        vec!["put media", "put manifest", "put session", "delete old"]
    );
}
