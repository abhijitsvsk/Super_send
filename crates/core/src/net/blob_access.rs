use iroh::EndpointId;
use iroh_blobs::Hash;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

const DEFAULT_GRANT_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// Explicit read authorization table for the local `iroh-blobs` provider.
///
/// Only hashes explicitly attached to a message offered to a specific trusted
/// peer can be pulled by that peer. Unsolicited pushes are always refused.
#[derive(Debug, Clone, Default)]
pub struct BlobAccessController {
    inner: Arc<RwLock<HashMap<(EndpointId, Hash), Instant>>>,
}

impl BlobAccessController {
    pub fn authorize_peer(&self, peer: EndpointId, hash: Hash) {
        self.authorize_peer_with_ttl(peer, hash, DEFAULT_GRANT_TTL);
    }

    pub fn authorize_peer_with_ttl(&self, peer: EndpointId, hash: Hash, ttl: Duration) {
        let now = Instant::now();
        let mut map = self.inner.write().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, exp| *exp > now);
        map.insert((peer, hash), now + ttl);
    }

    pub fn is_authorized(&self, peer: &EndpointId, hash: &Hash) -> bool {
        let now = Instant::now();
        let map = self.inner.read().unwrap_or_else(|e| e.into_inner());
        map.get(&(*peer, *hash)).map(|exp| *exp > now).unwrap_or(false)
    }

    pub fn revoke_peer(&self, peer: &EndpointId) {
        let mut map = self.inner.write().unwrap_or_else(|e| e.into_inner());
        map.retain(|(p, _), _| p != peer);
    }

    pub fn revoke_hash(&self, hash: &Hash) {
        let mut map = self.inner.write().unwrap_or_else(|e| e.into_inner());
        map.retain(|(_, h), _| h != hash);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn enforces_peer_and_hash_grants() {
        let ctrl = BlobAccessController::default();
        let p1 = SecretKey::generate().public();
        let p2 = SecretKey::generate().public();
        let h1 = Hash::new(b"file-1");
        let h2 = Hash::new(b"file-2");

        ctrl.authorize_peer(p1, h1);
        assert!(ctrl.is_authorized(&p1, &h1));
        assert!(!ctrl.is_authorized(&p1, &h2));
        assert!(!ctrl.is_authorized(&p2, &h1));
    }

    #[test]
    fn revoke_peer_and_revoke_hash_clear_grants() {
        let ctrl = BlobAccessController::default();
        let p1 = SecretKey::generate().public();
        let p2 = SecretKey::generate().public();
        let h1 = Hash::new(b"file-a");
        let h2 = Hash::new(b"file-b");

        ctrl.authorize_peer(p1, h1);
        ctrl.authorize_peer(p1, h2);
        ctrl.authorize_peer(p2, h1);

        ctrl.revoke_hash(&h1);
        assert!(!ctrl.is_authorized(&p1, &h1));
        assert!(!ctrl.is_authorized(&p2, &h1));
        assert!(ctrl.is_authorized(&p1, &h2));

        ctrl.revoke_peer(&p1);
        assert!(!ctrl.is_authorized(&p1, &h2));
    }
}
