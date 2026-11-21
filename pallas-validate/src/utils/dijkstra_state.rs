//! The ledger state a Dijkstra transaction reads, and the changes a transaction makes to it.
use super::{PoolParam, ValidationError};
use pallas_crypto::hash::{Hash, Hasher};
use pallas_primitives::{
    Coin, Epoch, UnitInterval, conway::GovActionId, dijkstra::StakeCredential,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A registered stake account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DijkstraAccount {
    pub balance: Coin,
    pub deposit: Coin,
}

/// The Blake2b-256 hash of a BLS public key in its uncompressed encoding, the ledger's `BlsVerKeyHash`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlsVerKeyHash(Hash<32>);

impl BlsVerKeyHash {
    /// The hash of the BLS public key `key`, compressed or uncompressed, or `None` when `key` is not a point.
    pub fn from_key(key: &[u8]) -> Option<Self> {
        let key = blst::min_sig::PublicKey::from_bytes(key).ok()?;
        Some(BlsVerKeyHash(Hasher::<256>::hash(&key.serialize())))
    }
}

impl AsRef<[u8]> for BlsVerKeyHash {
    fn as_ref(&self) -> &[u8] {
        self.0.as_ref()
    }
}

/// A registered stake pool, by the VRF key hashes and BLS key hashes of its active and future parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DijkstraPool {
    pub vrf: Hash<32>,
    pub future_vrf: Option<Hash<32>>,
    pub bls: Option<BlsVerKeyHash>,
    pub future_bls: Option<BlsVerKeyHash>,
}

/// The parameters of a pool, equal when the ledger holds them equal.
#[derive(Debug, Clone)]
pub struct DijkstraPoolParams(pub PoolParam);

impl PartialEq for DijkstraPoolParams {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&self.0, &other.0);
        let owners = |x: &PoolParam| x.pool_owners.iter().copied().collect::<BTreeSet<_>>();
        a.vrf_keyhash == b.vrf_keyhash
            && a.pledge == b.pledge
            && a.cost == b.cost
            && same_ratio(&a.margin, &b.margin)
            && credential(&a.reward_account) == credential(&b.reward_account)
            && owners(a) == owners(b)
            && a.relays == b.relays
            && a.pool_metadata == b.pool_metadata
    }
}

impl Eq for DijkstraPoolParams {}

/// Whether two ratios have the same value, where every ratio with a zero denominator is one value.
fn same_ratio(a: &UnitInterval, b: &UnitInterval) -> bool {
    let (an, ad) = (u128::from(a.numerator), u128::from(a.denominator));
    let (bn, bd) = (u128::from(b.numerator), u128::from(b.denominator));
    an * bd == bn * ad && (ad == 0) == (bd == 0)
}

/// The credential of a reward account, its header's type bits and its hash, without its network.
fn credential(account: &[u8]) -> Option<(u8, &[u8])> {
    account
        .split_first()
        .map(|(header, hash)| (header & 0xf0, hash))
}

/// A registered DRep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DijkstraDRep {
    pub deposit: Coin,
}

/// The hot credential state of a committee cold credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DijkstraCommitteeAuth {
    Hot(StakeCredential),
    Resigned,
}

/// The part of a governance action that later proposals and votes read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DijkstraProposalAction {
    ParameterChange { security_relevant: bool },
    HardForkInitiation { version: (u64, u64) },
    TreasuryWithdrawals,
    NoConfidence,
    UpdateCommittee { added: Vec<StakeCredential> },
    NewConstitution,
    Information,
}

/// A proposal in the governance state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DijkstraProposal {
    pub action: DijkstraProposalAction,
    pub expires_after: Epoch,
}

/// The last enacted action of each purpose whose proposals name a predecessor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DijkstraGovRoots {
    pub parameter_change: Option<GovActionId>,
    pub hard_fork: Option<GovActionId>,
    pub committee: Option<GovActionId>,
    pub constitution: Option<GovActionId>,
}

/// Read access to the ledger state the Dijkstra rules consult.
pub trait DijkstraLedgerState {
    fn epoch(&self) -> Epoch;
    fn treasury(&self) -> Result<Coin, ValidationError>;
    fn account(
        &self,
        credential: &StakeCredential,
    ) -> Result<Option<DijkstraAccount>, ValidationError>;
    fn pool(&self, operator: &Hash<28>) -> Result<Option<DijkstraPool>, ValidationError>;
    /// The number of registered pools whose active or future parameters name the VRF key hash.
    fn vrf_count(&self, vrf: &Hash<32>) -> Result<u64, ValidationError>;
    /// Whether the active or future parameters of a registered pool hold the BLS key.
    fn bls_key_registered(&self, key: &BlsVerKeyHash) -> Result<bool, ValidationError>;
    /// The future parameters of a registered pool if it has them, else its active ones.
    fn latest_pool_params(
        &self,
        operator: &Hash<28>,
    ) -> Result<Option<DijkstraPoolParams>, ValidationError>;
    fn drep(&self, credential: &StakeCredential) -> Result<Option<DijkstraDRep>, ValidationError>;
    /// The elected committee members and their expiry epochs, absent after a no confidence motion.
    fn committee(&self) -> Result<Option<BTreeMap<StakeCredential, Epoch>>, ValidationError>;
    fn committee_auths(
        &self,
    ) -> Result<BTreeMap<StakeCredential, DijkstraCommitteeAuth>, ValidationError>;
    fn proposals(&self) -> Result<Vec<(GovActionId, DijkstraProposal)>, ValidationError>;
    fn roots(&self) -> Result<DijkstraGovRoots, ValidationError>;
    fn guardrail_script(&self) -> Result<Option<Hash<28>>, ValidationError>;
}

/// The changes one or more transactions make to the ledger state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DijkstraLedgerDelta {
    pub accounts: BTreeMap<StakeCredential, Option<DijkstraAccount>>,
    pub pools: BTreeMap<Hash<28>, DijkstraPool>,
    pub vrf_counts: BTreeMap<Hash<32>, i64>,
    /// Each BLS key hash a pool's parameters took, as true, or released, as false.
    pub bls_keys: BTreeMap<BlsVerKeyHash, bool>,
    /// The latest parameters of each pool a certificate registered.
    pub pool_params: BTreeMap<Hash<28>, DijkstraPoolParams>,
    pub dreps: BTreeMap<StakeCredential, Option<DijkstraDRep>>,
    pub committee_auths: BTreeMap<StakeCredential, DijkstraCommitteeAuth>,
    pub proposals: Vec<(GovActionId, DijkstraProposal)>,
}

impl DijkstraLedgerDelta {
    /// Adds the changes of a later transaction.
    pub fn extend(&mut self, later: DijkstraLedgerDelta) {
        self.accounts.extend(later.accounts);
        self.pools.extend(later.pools);
        for (vrf, change) in later.vrf_counts {
            *self.vrf_counts.entry(vrf).or_default() += change;
        }
        self.bls_keys.extend(later.bls_keys);
        self.pool_params.extend(later.pool_params);
        self.dreps.extend(later.dreps);
        self.committee_auths.extend(later.committee_auths);
        self.proposals.extend(later.proposals);
    }
}

/// A ledger state with changes laid over it.
#[derive(Debug, Clone)]
pub struct DijkstraLedgerOverlay<'a, S: ?Sized> {
    pub base: &'a S,
    pub delta: DijkstraLedgerDelta,
}

impl<'a, S: DijkstraLedgerState + ?Sized> DijkstraLedgerOverlay<'a, S> {
    pub fn new(base: &'a S) -> Self {
        DijkstraLedgerOverlay {
            base,
            delta: DijkstraLedgerDelta::default(),
        }
    }
}

impl<S: DijkstraLedgerState + ?Sized> DijkstraLedgerState for DijkstraLedgerOverlay<'_, S> {
    fn epoch(&self) -> Epoch {
        self.base.epoch()
    }
    fn treasury(&self) -> Result<Coin, ValidationError> {
        self.base.treasury()
    }
    fn account(
        &self,
        credential: &StakeCredential,
    ) -> Result<Option<DijkstraAccount>, ValidationError> {
        match self.delta.accounts.get(credential) {
            Some(account) => Ok(*account),
            None => self.base.account(credential),
        }
    }
    fn pool(&self, operator: &Hash<28>) -> Result<Option<DijkstraPool>, ValidationError> {
        match self.delta.pools.get(operator) {
            Some(pool) => Ok(Some(*pool)),
            None => self.base.pool(operator),
        }
    }
    fn vrf_count(&self, vrf: &Hash<32>) -> Result<u64, ValidationError> {
        let base = i64::try_from(self.base.vrf_count(vrf)?).unwrap_or(i64::MAX);
        let change = self.delta.vrf_counts.get(vrf).copied().unwrap_or(0);
        Ok(u64::try_from(base.saturating_add(change)).unwrap_or(0))
    }
    fn bls_key_registered(&self, key: &BlsVerKeyHash) -> Result<bool, ValidationError> {
        match self.delta.bls_keys.get(key) {
            Some(held) => Ok(*held),
            None => self.base.bls_key_registered(key),
        }
    }
    fn latest_pool_params(
        &self,
        operator: &Hash<28>,
    ) -> Result<Option<DijkstraPoolParams>, ValidationError> {
        match self.delta.pool_params.get(operator) {
            Some(params) => Ok(Some(params.clone())),
            None => self.base.latest_pool_params(operator),
        }
    }
    fn drep(&self, credential: &StakeCredential) -> Result<Option<DijkstraDRep>, ValidationError> {
        match self.delta.dreps.get(credential) {
            Some(drep) => Ok(*drep),
            None => self.base.drep(credential),
        }
    }
    fn committee(&self) -> Result<Option<BTreeMap<StakeCredential, Epoch>>, ValidationError> {
        self.base.committee()
    }
    fn committee_auths(
        &self,
    ) -> Result<BTreeMap<StakeCredential, DijkstraCommitteeAuth>, ValidationError> {
        let mut auths = self.base.committee_auths()?;
        auths.extend(self.delta.committee_auths.clone());
        Ok(auths)
    }
    fn proposals(&self) -> Result<Vec<(GovActionId, DijkstraProposal)>, ValidationError> {
        let mut proposals = self.base.proposals()?;
        proposals.extend(self.delta.proposals.iter().cloned());
        Ok(proposals)
    }
    fn roots(&self) -> Result<DijkstraGovRoots, ValidationError> {
        self.base.roots()
    }
    fn guardrail_script(&self) -> Result<Option<Hash<28>>, ValidationError> {
        self.base.guardrail_script()
    }
}

/// An owned ledger state in which an account absent from `accounts` is unknown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DijkstraLedgerSnapshot {
    pub epoch: Epoch,
    pub treasury: Coin,
    pub accounts: HashMap<StakeCredential, Option<DijkstraAccount>>,
    pub pools: HashMap<Hash<28>, DijkstraPool>,
    pub vrf_counts: HashMap<Hash<32>, u64>,
    pub bls_keys: HashSet<BlsVerKeyHash>,
    pub pool_params: HashMap<Hash<28>, DijkstraPoolParams>,
    pub dreps: HashMap<StakeCredential, DijkstraDRep>,
    pub committee: Option<BTreeMap<StakeCredential, Epoch>>,
    pub committee_auths: BTreeMap<StakeCredential, DijkstraCommitteeAuth>,
    pub proposals: Vec<(GovActionId, DijkstraProposal)>,
    pub roots: DijkstraGovRoots,
    pub guardrail_script: Option<Hash<28>>,
}

impl DijkstraLedgerSnapshot {
    /// Writes the changes into the snapshot.
    pub fn apply(&mut self, delta: DijkstraLedgerDelta) {
        self.accounts.extend(delta.accounts);
        self.pools.extend(delta.pools);
        for (vrf, change) in delta.vrf_counts {
            let count = self.vrf_counts.entry(vrf).or_default();
            *count = u64::try_from(i64::try_from(*count).unwrap_or(i64::MAX) + change).unwrap_or(0);
        }
        self.vrf_counts.retain(|_, count| *count != 0);
        for (key, held) in delta.bls_keys {
            match held {
                true => self.bls_keys.insert(key),
                false => self.bls_keys.remove(&key),
            };
        }
        self.pool_params.extend(delta.pool_params);
        for (credential, drep) in delta.dreps {
            match drep {
                Some(drep) => self.dreps.insert(credential, drep),
                None => self.dreps.remove(&credential),
            };
        }
        self.committee_auths.extend(delta.committee_auths);
        self.proposals.extend(delta.proposals);
    }
}

impl DijkstraLedgerState for DijkstraLedgerSnapshot {
    fn epoch(&self) -> Epoch {
        self.epoch
    }
    fn treasury(&self) -> Result<Coin, ValidationError> {
        Ok(self.treasury)
    }
    fn account(
        &self,
        credential: &StakeCredential,
    ) -> Result<Option<DijkstraAccount>, ValidationError> {
        self.accounts.get(credential).copied().ok_or_else(|| {
            ValidationError::DijkstraLedgerStateUnavailable(format!("{credential:?}"))
        })
    }
    fn pool(&self, operator: &Hash<28>) -> Result<Option<DijkstraPool>, ValidationError> {
        Ok(self.pools.get(operator).copied())
    }
    fn vrf_count(&self, vrf: &Hash<32>) -> Result<u64, ValidationError> {
        Ok(self.vrf_counts.get(vrf).copied().unwrap_or(0))
    }
    fn bls_key_registered(&self, key: &BlsVerKeyHash) -> Result<bool, ValidationError> {
        Ok(self.bls_keys.contains(key))
    }
    fn latest_pool_params(
        &self,
        operator: &Hash<28>,
    ) -> Result<Option<DijkstraPoolParams>, ValidationError> {
        Ok(self.pool_params.get(operator).cloned())
    }
    fn drep(&self, credential: &StakeCredential) -> Result<Option<DijkstraDRep>, ValidationError> {
        Ok(self.dreps.get(credential).copied())
    }
    fn committee(&self) -> Result<Option<BTreeMap<StakeCredential, Epoch>>, ValidationError> {
        Ok(self.committee.clone())
    }
    fn committee_auths(
        &self,
    ) -> Result<BTreeMap<StakeCredential, DijkstraCommitteeAuth>, ValidationError> {
        Ok(self.committee_auths.clone())
    }
    fn proposals(&self) -> Result<Vec<(GovActionId, DijkstraProposal)>, ValidationError> {
        Ok(self.proposals.clone())
    }
    fn roots(&self) -> Result<DijkstraGovRoots, ValidationError> {
        Ok(self.roots.clone())
    }
    fn guardrail_script(&self) -> Result<Option<Hash<28>>, ValidationError> {
        Ok(self.guardrail_script)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pallas_primitives::RationalNumber;

    fn params() -> PoolParam {
        PoolParam {
            vrf_keyhash: [1; 32].into(),
            pledge: 10,
            cost: 20,
            margin: RationalNumber {
                numerator: 1,
                denominator: 2,
            },
            reward_account: [[0xe0].as_slice(), &[3; 28]].concat().into(),
            pool_owners: vec![[4; 28].into(), [5; 28].into()],
            relays: vec![],
            pool_metadata: None,
        }
    }

    fn same(change: impl FnOnce(&mut PoolParam)) -> bool {
        let mut changed = params();
        change(&mut changed);
        DijkstraPoolParams(params()) == DijkstraPoolParams(changed)
    }

    #[test]
    fn pool_params_are_equal_by_margin_value_owner_set_and_account_credential() {
        let ratio = |numerator, denominator| RationalNumber {
            numerator,
            denominator,
        };
        assert!(same_ratio(
            &ratio(u64::MAX / 3, u64::MAX),
            &ratio(u64::MAX / 5, u64::MAX / 5 * 3)
        ));
        assert!(!same_ratio(&ratio(0, 0), &ratio(0, 1)));
        assert!(same(|_| ()));
        assert!(same(|x| x.margin = ratio(u64::MAX / 2, u64::MAX - 1)));
        assert!(same(|x| x.pool_owners.reverse()));
        assert!(same(
            |x| x.reward_account = [[0xe1].as_slice(), &[3; 28]].concat().into()
        ));
        assert!(!same(|x| x.margin = ratio(1, 3)));
        assert!(!same(|x| x.pool_owners.truncate(1)));
        assert!(!same(
            |x| x.reward_account = [[0xf0].as_slice(), &[3; 28]].concat().into()
        ));
        assert!(!same(|x| x.pledge = 11));
    }

    #[test]
    fn a_bls_key_hashes_alike_in_either_encoding() {
        let secret = blst::min_sig::SecretKey::key_gen(&[7; 32], &[]).unwrap();
        let public = secret.sk_to_pk();
        let compressed = BlsVerKeyHash::from_key(&public.compress());
        assert!(compressed.is_some());
        assert_eq!(compressed, BlsVerKeyHash::from_key(&public.serialize()));
        assert_eq!(BlsVerKeyHash::from_key(&[1; 96]), None);
    }
}
