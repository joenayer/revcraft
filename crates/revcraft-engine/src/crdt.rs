//! Pure-Rust Git-Native State-Based CRDT BIM Worksharing.
//!
//! Replaces Autodesk Revit's proprietary Central-File binary lock server with a
//! provably convergent CvRDT (Commutative, Associative, Idempotent):
//! - Hybrid Logical Clock (`Hlc`) with strict total order `(ts_ms, counter, peer)`.
//! - Monotonic LWW-Element-Map (`elements` + `tombstones` retained across `merge`
//!   so out-of-order and multi-peer merges always converge to the exact same state).
//! - Remove-wins on exact HLC tie; re-add ticks strictly past tombstone.
//! - Soft-lock workset advisory (`workset_claims` / `workset_owner`) that warns
//!   without ever blocking offline or autonomous AI-agent edits.
//! - Git-ref persistence (`refs/revcraft/worksets/<peer>`) via CAS `git update-ref`.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// Hybrid Logical Clock with deterministic total order `(ts_ms, counter, peer)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Hlc {
    pub ts_ms: u64,
    pub counter: u32,
    pub peer: String,
}

impl Hlc {
    pub fn new(peer: impl Into<String>, ts_ms: u64) -> Self {
        Self {
            ts_ms,
            counter: 0,
            peer: peer.into(),
        }
    }

    /// Advances the local clock given current physical wall-clock `now_ms`.
    pub fn tick(&mut self, now_ms: u64) -> Self {
        if now_ms > self.ts_ms {
            self.ts_ms = now_ms;
            self.counter = 0;
        } else {
            self.counter = self.counter.saturating_add(1);
        }
        self.clone()
    }

    /// Observes a remote HLC and advances local clock monotonically.
    pub fn observe(&mut self, remote: &Self, now_ms: u64) -> Self {
        let max_ts = self.ts_ms.max(remote.ts_ms).max(now_ms);
        if max_ts == self.ts_ms && max_ts == remote.ts_ms {
            self.counter = self.counter.max(remote.counter).saturating_add(1);
        } else if max_ts == self.ts_ms {
            self.counter = self.counter.saturating_add(1);
        } else if max_ts == remote.ts_ms {
            self.ts_ms = max_ts;
            self.counter = remote.counter.saturating_add(1);
        } else {
            self.ts_ms = max_ts;
            self.counter = 0;
        }
        self.clone()
    }
}

/// Last-Write-Wins entry stamped by an `Hlc`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LwwEntry<T> {
    pub value: T,
    pub clock: Hlc,
}

/// Compact semantic BIM element patch carried inside the CRDT map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BimElementPatch {
    pub category: String,
    pub workset: String,
    pub payload_json: String,
}

/// Category of concurrent BIM worksharing conflict detected during merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    ConcurrentEdit,
    ConcurrentEditDelete,
    ConcurrentWorksetClaim,
}

/// Non-blocking conflict notice surfaced to humans and AI agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictNotice {
    pub kind: ConflictKind,
    pub key: String,
    pub local_peer: String,
    pub remote_peer: String,
    pub winner_peer: String,
    pub detail: String,
}

/// Result summary from merging a remote `CrdtBimDoc` into local state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeReport {
    pub merged_elements: usize,
    pub merged_tombstones: usize,
    pub active_elements: usize,
    pub conflicts: Vec<ConflictNotice>,
}

/// Pure-Rust state-based CRDT BIM Worksharing Document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrdtBimDoc {
    pub clock: Hlc,
    /// Element key (e.g. `"Wall:W1"`) -> LWW patch entry.
    pub elements: BTreeMap<String, LwwEntry<BimElementPatch>>,
    /// Element key -> tombstone HLC (retained monotonically for semilattice convergence).
    pub tombstones: BTreeMap<String, Hlc>,
    /// Advisory soft-lock workset ownership (`workset_name -> LwwEntry<Option<peer>>`).
    pub workset_claims: BTreeMap<String, LwwEntry<Option<String>>>,
    /// Window (ms) within which two edits from distinct peers are flagged as concurrent.
    pub conflict_window_ms: u64,
    /// Per-peer acknowledgment vector (`ack_peer -> (origin_peer -> physical_ms)`)
    /// used to compute the causal stability barrier for safe tombstone GC.
    /// Maps `ack_peer -> (origin_peer -> (ts_ms, counter))` so same-millisecond burst edits
    /// with `counter > 0` are never prematurely garbage-collected.
    #[serde(default)]
    pub ack_vector: BTreeMap<String, BTreeMap<String, (u64, u32)>>,
}

impl CrdtBimDoc {
    pub fn new(peer: impl Into<String>, now_ms: u64) -> Self {
        Self {
            clock: Hlc::new(peer, now_ms),
            elements: BTreeMap::new(),
            tombstones: BTreeMap::new(),
            workset_claims: BTreeMap::new(),
            conflict_window_ms: 60_000,
            ack_vector: BTreeMap::new(),
        }
    }

    /// Records that `ack_peer` has causally observed all mutations from `origin_peer`
    /// up to `(observed_ms, observed_counter)` (monotonic pointwise max).
    pub fn record_ack(
        &mut self,
        ack_peer: &str,
        origin_peer: &str,
        observed_ms: u64,
        observed_counter: u32,
    ) {
        let entry = self
            .ack_vector
            .entry(ack_peer.to_string())
            .or_default()
            .entry(origin_peer.to_string())
            .or_insert((0, 0));
        if (observed_ms, observed_counter) > *entry {
            *entry = (observed_ms, observed_counter);
        }
    }

    /// Compacts only tombstones that have crossed the causal stability barrier across all
    /// `active_peers` (`forall j in active_peers: ack_vector[j][tomb.peer] >= (tomb.ts_ms, tomb.counter)`).
    /// Returns the number of safely garbage-collected tombstones.
    pub fn compact_stable_tombstones(&mut self, active_peers: &[&str]) -> usize {
        if active_peers.is_empty() {
            return 0;
        }
        let before = self.tombstones.len();
        self.tombstones.retain(|key, tomb| {
            let tomb_ver = (tomb.ts_ms, tomb.counter);
            let stable = active_peers.iter().all(|peer| {
                self.ack_vector
                    .get(*peer)
                    .and_then(|m| m.get(&tomb.peer))
                    .is_some_and(|&ack_ver| ack_ver >= tomb_ver)
            });
            if stable {
                // Also drop any superseded older element payload
                if let Some(el) = self.elements.get(key)
                    && el.clock <= *tomb
                {
                    self.elements.remove(key);
                }
                false
            } else {
                true
            }
        });
        before.saturating_sub(self.tombstones.len())
    }

    /// Extracts a delta-state `CrdtBimDoc` containing only elements, tombstones, and claims
    /// strictly newer than `(since_ms, 0)` (including same-millisecond `counter > 0` mutations)
    /// for bandwidth-efficient Git-ref delta shipping.
    pub fn delta_since(&self, since_ms: u64) -> Self {
        let since = (since_ms, 0u32);
        Self {
            clock: self.clock.clone(),
            elements: self
                .elements
                .iter()
                .filter(|(_, e)| (e.clock.ts_ms, e.clock.counter) > since)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            tombstones: self
                .tombstones
                .iter()
                .filter(|(_, c)| (c.ts_ms, c.counter) > since)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            workset_claims: self
                .workset_claims
                .iter()
                .filter(|(_, c)| (c.clock.ts_ms, c.clock.counter) > since)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            conflict_window_ms: self.conflict_window_ms,
            ack_vector: BTreeMap::new(),
        }
    }

    /// Upserts an element, ticking strictly past any existing tombstone so re-adds win.
    pub fn upsert_element(
        &mut self,
        key: impl Into<String>,
        patch: BimElementPatch,
        now_ms: u64,
    ) -> Hlc {
        let key = key.into();
        if let Some(tomb) = self.tombstones.get(&key).cloned() {
            self.clock.observe(&tomb, now_ms);
        }
        let stamp = self.clock.tick(now_ms);
        self.elements.insert(
            key,
            LwwEntry {
                value: patch,
                clock: stamp.clone(),
            },
        );
        stamp
    }

    /// Deletes an element by recording a monotonic tombstone HLC.
    pub fn delete_element(&mut self, key: impl Into<String>, now_ms: u64) -> Hlc {
        let key = key.into();
        if let Some(existing) = self.elements.get(&key) {
            let ec = existing.clock.clone();
            self.clock.observe(&ec, now_ms);
        }
        let stamp = self.clock.tick(now_ms);
        self.tombstones.insert(key, stamp.clone());
        stamp
    }

    /// Advisory soft-lock claim on a workset (never blocks offline/agent edits).
    pub fn claim_workset(&mut self, workset: impl Into<String>, now_ms: u64) -> Hlc {
        let workset = workset.into();
        let stamp = self.clock.tick(now_ms);
        let peer = self.clock.peer.clone();
        self.workset_claims.insert(
            workset,
            LwwEntry {
                value: Some(peer),
                clock: stamp.clone(),
            },
        );
        stamp
    }

    /// Relinquishes an advisory workset claim.
    pub fn relinquish_workset(&mut self, workset: impl Into<String>, now_ms: u64) -> Hlc {
        let workset = workset.into();
        let stamp = self.clock.tick(now_ms);
        self.workset_claims.insert(
            workset,
            LwwEntry {
                value: None,
                clock: stamp.clone(),
            },
        );
        stamp
    }

    /// Returns the current advisory owner of `workset`, if any.
    pub fn workset_owner(&self, workset: &str) -> Option<&str> {
        self.workset_claims
            .get(workset)
            .and_then(|e| e.value.as_deref())
    }

    /// Returns whether `key` is currently live (exists and strictly newer than any tombstone).
    /// Remove-wins on exact HLC tie.
    pub fn is_live(&self, key: &str) -> bool {
        let Some(entry) = self.elements.get(key) else {
            return false;
        };
        match self.tombstones.get(key) {
            Some(tomb) => entry.clock > *tomb,
            None => true,
        }
    }

    /// Returns all live elements in deterministic key order.
    pub fn active_elements(&self) -> BTreeMap<&str, &BimElementPatch> {
        self.elements
            .iter()
            .filter(|(k, _)| self.is_live(k))
            .map(|(k, e)| (k.as_str(), &e.value))
            .collect()
    }

    /// Join-semilattice merge (provably Commutative, Associative, Idempotent on state).
    /// Monotonically retains `elements` and `tombstones` without pruning inside `merge`.
    pub fn merge(&mut self, remote: &Self, now_ms: u64) -> MergeReport {
        self.clock.observe(&remote.clock, now_ms);
        let mut conflicts = Vec::new();
        let mut merged_elements = 0usize;
        let mut merged_tombstones = 0usize;

        // 1. Merge elements (pointwise max by Hlc)
        for (key, r_entry) in &remote.elements {
            match self.elements.get(key) {
                None => {
                    self.elements.insert(key.clone(), r_entry.clone());
                    merged_elements += 1;
                }
                Some(l_entry) => {
                    if l_entry.clock != r_entry.clock
                        && l_entry.clock.peer != r_entry.clock.peer
                        && l_entry.clock.ts_ms.abs_diff(r_entry.clock.ts_ms)
                            <= self.conflict_window_ms
                        && l_entry.value != r_entry.value
                    {
                        let winner = if r_entry.clock > l_entry.clock {
                            r_entry.clock.peer.clone()
                        } else {
                            l_entry.clock.peer.clone()
                        };
                        conflicts.push(ConflictNotice {
                            kind: ConflictKind::ConcurrentEdit,
                            key: key.clone(),
                            local_peer: l_entry.clock.peer.clone(),
                            remote_peer: r_entry.clock.peer.clone(),
                            winner_peer: winner,
                            detail: format!("concurrent edit on {key} resolved by HLC LWW"),
                        });
                    }
                    if r_entry.clock > l_entry.clock {
                        self.elements.insert(key.clone(), r_entry.clone());
                        merged_elements += 1;
                    }
                }
            }
        }

        // 2. Merge tombstones (pointwise max by Hlc)
        for (key, r_tomb) in &remote.tombstones {
            let update = match self.tombstones.get(key) {
                None => true,
                Some(l_tomb) => r_tomb > l_tomb,
            };
            if update {
                self.tombstones.insert(key.clone(), r_tomb.clone());
                merged_tombstones += 1;
            }
        }

        // 3. Detect concurrent edit vs delete notices
        let all_keys: BTreeSet<&String> =
            self.elements.keys().chain(self.tombstones.keys()).collect();
        for key in all_keys {
            if let (Some(e), Some(t)) = (self.elements.get(key), self.tombstones.get(key))
                && e.clock.peer != t.peer
                && e.clock.ts_ms.abs_diff(t.ts_ms) <= self.conflict_window_ms
            {
                let winner = if e.clock > *t {
                    e.clock.peer.clone()
                } else {
                    t.peer.clone()
                };
                conflicts.push(ConflictNotice {
                    kind: ConflictKind::ConcurrentEditDelete,
                    key: key.clone(),
                    local_peer: e.clock.peer.clone(),
                    remote_peer: t.peer.clone(),
                    winner_peer: winner,
                    detail: format!("concurrent edit/delete on {key} (remove-wins on HLC tie)"),
                });
            }
        }

        // 4. Merge advisory workset claims (pointwise max by Hlc)
        for (ws, r_claim) in &remote.workset_claims {
            match self.workset_claims.get(ws) {
                None => {
                    self.workset_claims.insert(ws.clone(), r_claim.clone());
                }
                Some(l_claim) => {
                    if l_claim.clock != r_claim.clock
                        && l_claim.value.is_some()
                        && r_claim.value.is_some()
                        && l_claim.value != r_claim.value
                        && l_claim.clock.ts_ms.abs_diff(r_claim.clock.ts_ms)
                            <= self.conflict_window_ms
                    {
                        let winner = if r_claim.clock > l_claim.clock {
                            r_claim.clock.peer.clone()
                        } else {
                            l_claim.clock.peer.clone()
                        };
                        conflicts.push(ConflictNotice {
                            kind: ConflictKind::ConcurrentWorksetClaim,
                            key: ws.clone(),
                            local_peer: l_claim.clock.peer.clone(),
                            remote_peer: r_claim.clock.peer.clone(),
                            winner_peer: winner,
                            detail: format!("concurrent advisory claim on workset {ws}"),
                        });
                    }
                    if r_claim.clock > l_claim.clock {
                        self.workset_claims.insert(ws.clone(), r_claim.clone());
                    }
                }
            }
        }

        // 5. Merge causal stability ack_vector (pointwise max) and record our observation of remote.
        for (ack_peer, origins) in &remote.ack_vector {
            for (origin_peer, &(obs_ms, obs_ctr)) in origins {
                self.record_ack(ack_peer, origin_peer, obs_ms, obs_ctr);
            }
        }
        let local_peer = self.clock.peer.clone();
        self.record_ack(
            &local_peer,
            &remote.clock.peer,
            remote.clock.ts_ms,
            remote.clock.counter,
        );
        self.record_ack(
            &local_peer,
            &local_peer,
            self.clock.ts_ms,
            self.clock.counter,
        );

        MergeReport {
            merged_elements,
            merged_tombstones,
            active_elements: self.active_elements().len(),
            conflicts,
        }
    }

    /// Canonical deterministic JSON serialization for Git blob storage.
    pub fn to_canonical_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

/// Validates a peer identifier for safe Git ref construction (`refs/revcraft/worksets/<peer>`).
pub fn sanitize_peer_name(peer: &str) -> Result<String, String> {
    let trimmed = peer.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("peer name must be 1..=64 characters".into());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("peer name must contain only [A-Za-z0-9_-]".into());
    }
    Ok(trimmed.to_string())
}

/// Writes `doc` to a Git blob and updates `refs/revcraft/worksets/<peer>` using CAS `git update-ref`.
pub fn write_git_workset_ref(repo_dir: &Path, doc: &CrdtBimDoc) -> Result<String, String> {
    let peer = sanitize_peer_name(&doc.clock.peer)?;
    let ref_name = format!("refs/revcraft/worksets/{peer}");
    let json = doc
        .to_canonical_json()
        .map_err(|e| format!("serialize CRDT doc: {e}"))?;

    // Hash JSON into Git object store
    let mut hash_cmd = Command::new("git")
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(repo_dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn git hash-object: {e}"))?;
    {
        use std::io::Write as _;
        if let Some(mut stdin) = hash_cmd.stdin.take() {
            stdin
                .write_all(json.as_bytes())
                .map_err(|e| format!("write git stdin: {e}"))?;
        }
    }
    let out = hash_cmd
        .wait_with_output()
        .map_err(|e| format!("wait git hash-object: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git hash-object failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let blob_oid = String::from_utf8_lossy(&out.stdout).trim().to_string();

    // Read existing ref (if any) for compare-and-swap
    let old_out = Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", &ref_name])
        .current_dir(repo_dir)
        .output()
        .map_err(|e| format!("git rev-parse: {e}"))?;
    let old_oid = if old_out.status.success() {
        String::from_utf8_lossy(&old_out.stdout).trim().to_string()
    } else {
        "0000000000000000000000000000000000000000".to_string()
    };

    let upd = Command::new("git")
        .args(["update-ref", &ref_name, &blob_oid, &old_oid])
        .current_dir(repo_dir)
        .output()
        .map_err(|e| format!("git update-ref: {e}"))?;
    if !upd.status.success() {
        return Err(format!(
            "git update-ref CAS failed: {}",
            String::from_utf8_lossy(&upd.stderr)
        ));
    }
    Ok(blob_oid)
}

/// Reads all peer `CrdtBimDoc` blobs stored under `refs/revcraft/worksets/*`.
pub fn read_git_workset_refs(repo_dir: &Path) -> Result<Vec<(String, CrdtBimDoc)>, String> {
    let list = Command::new("git")
        .args([
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/revcraft/worksets/",
        ])
        .current_dir(repo_dir)
        .output()
        .map_err(|e| format!("git for-each-ref: {e}"))?;
    if !list.status.success() {
        return Err(format!(
            "git for-each-ref failed: {}",
            String::from_utf8_lossy(&list.stderr)
        ));
    }
    let mut docs = Vec::new();
    for line in String::from_utf8_lossy(&list.stdout).lines() {
        let mut parts = line.split_whitespace();
        let (Some(ref_name), Some(oid)) = (parts.next(), parts.next()) else {
            continue;
        };
        let cat = Command::new("git")
            .args(["cat-file", "blob", oid])
            .current_dir(repo_dir)
            .output()
            .map_err(|e| format!("git cat-file: {e}"))?;
        if cat.status.success() {
            let text = String::from_utf8_lossy(&cat.stdout);
            if let Ok(doc) = CrdtBimDoc::from_json(&text) {
                docs.push((ref_name.to_string(), doc));
            }
        }
    }
    Ok(docs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(cat: &str, ws: &str, val: &str) -> BimElementPatch {
        BimElementPatch {
            category: cat.into(),
            workset: ws.into(),
            payload_json: val.into(),
        }
    }

    #[test]
    fn crdt_merge_is_commutative_associative_and_idempotent() {
        let mut a = CrdtBimDoc::new("peer-a", 1_000);
        let mut b = CrdtBimDoc::new("peer-b", 1_005);
        let mut c = CrdtBimDoc::new("peer-c", 1_010);

        a.upsert_element("Wall:W1", patch("Walls", "Arch", "{\"h\":3.0}"), 1_001);
        b.upsert_element("Wall:W1", patch("Walls", "Arch", "{\"h\":3.5}"), 1_006);
        b.upsert_element("Door:D1", patch("Doors", "Arch", "{\"w\":0.9}"), 1_007);
        c.delete_element("Door:D1", 1_020);
        a.claim_workset("Structure", 1_002);
        c.claim_workset("Structure", 1_012);

        // (A U B) U C
        let mut ab_c = a.clone();
        ab_c.merge(&b, 2_000);
        ab_c.merge(&c, 2_001);

        // A U (B U C)
        let mut bc = b.clone();
        bc.merge(&c, 2_000);
        let mut a_bc = a.clone();
        a_bc.merge(&bc, 2_001);

        // (C U A) U B (commutativity)
        let mut ca_b = c.clone();
        ca_b.merge(&a, 2_000);
        ca_b.merge(&b, 2_001);

        assert_eq!(ab_c.elements, a_bc.elements);
        assert_eq!(ab_c.tombstones, a_bc.tombstones);
        assert_eq!(ab_c.workset_claims, a_bc.workset_claims);

        assert_eq!(ab_c.elements, ca_b.elements);
        assert_eq!(ab_c.tombstones, ca_b.tombstones);
        assert_eq!(ab_c.workset_claims, ca_b.workset_claims);

        // Idempotency: merge(X, X) preserves state
        let before_elems = ab_c.elements.clone();
        let before_tombs = ab_c.tombstones.clone();
        ab_c.merge(&ab_c.clone(), 3_000);
        assert_eq!(ab_c.elements, before_elems);
        assert_eq!(ab_c.tombstones, before_tombs);

        // Door:D1 deleted by C at 1020 > B's insert at 1007 -> not live
        assert!(!ab_c.is_live("Door:D1"));
        // Wall:W1 live with B's newer value
        assert!(ab_c.is_live("Wall:W1"));
        assert_eq!(ab_c.workset_owner("Structure"), Some("peer-c"));

        // Re-add ticks past tombstone and revives Door:D1
        ab_c.upsert_element("Door:D1", patch("Doors", "Arch", "{\"w\":1.0}"), 3_010);
        assert!(ab_c.is_live("Door:D1"));
    }

    #[test]
    fn causal_stability_barrier_gc_and_delta_extraction() {
        let mut a = CrdtBimDoc::new("peer-a", 1_000);
        let mut b = CrdtBimDoc::new("peer-b", 1_000);

        a.upsert_element("Wall:W1", patch("Walls", "Arch", "{}"), 1_010);
        a.delete_element("Wall:W1", 1_020);
        a.upsert_element("Wall:W2", patch("Walls", "Arch", "{}"), 1_050);

        // Delta since 1_015 should contain tombstone for Wall:W1 and upsert for Wall:W2
        let delta = a.delta_since(1_015);
        assert!(delta.tombstones.contains_key("Wall:W1"));
        assert!(delta.elements.contains_key("Wall:W2"));
        assert!(!delta.elements.contains_key("Wall:W1"));

        // Before peer-b acks peer-a >= (1_020, 0), tombstone must NOT be compacted
        a.record_ack("peer-a", "peer-a", 1_050, 0);
        assert_eq!(a.compact_stable_tombstones(&["peer-a", "peer-b"]), 0);
        assert!(a.tombstones.contains_key("Wall:W1"));

        // Once peer-b merges delta (which auto-records peer-b's ack) and peer-a merges peer-b back,
        // tombstone crosses the causal stability barrier and is safely GC'd.
        b.merge(&delta, 1_060);
        a.merge(&b, 1_070);
        assert_eq!(a.compact_stable_tombstones(&["peer-a", "peer-b"]), 1);
        assert!(!a.tombstones.contains_key("Wall:W1"));
        assert!(a.is_live("Wall:W2"));
    }
}
