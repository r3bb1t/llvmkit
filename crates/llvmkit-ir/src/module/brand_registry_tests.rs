//! Registry internals that the public surface cannot reach.
//!
//! The public brand behaviour lives in `tests/module_brands.rs`; what needs
//! crate-private access is the poisoning-recovery path, because nothing a user
//! can call runs inside the registry's critical section.

use super::{BRANDS, BrandState, Module, ModuleBrand, lock_brands};

/// Poison [`BRANDS`] by panicking on a thread that holds its guard.
///
/// This is the only way to reach the poisoned state at all: every real critical
/// section is a single infallible map operation, so the registry cannot poison
/// itself. Recovery still has to work — otherwise one unrelated panic anywhere
/// in a process would brick every later module construction.
fn poison_the_registry() {
    let poisoning = std::thread::spawn(|| {
        let _guard = lock_brands();
        panic!("deliberately poisoning the brand registry");
    })
    .join();
    assert!(poisoning.is_err(), "the poisoning thread must panic");
    assert!(BRANDS.is_poisoned(), "the registry should now be poisoned");
}

/// After poisoning, claiming and releasing brands still works: both sides take
/// the lock with `unwrap_or_else(PoisonError::into_inner)`, which is sound here
/// because a single map operation has no partially-applied state to observe.
#[test]
fn a_poisoned_registry_still_claims_and_releases() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct AfterPoison;
    impl ModuleBrand for AfterPoison {}

    poison_the_registry();

    // Claim ...
    let module =
        Module::branded::<AfterPoison, _>("after-poison").expect("claim despite poisoning");
    assert_eq!(module.name(), "after-poison");
    assert!(matches!(
        lock_brands().get(&core::any::TypeId::of::<AfterPoison>()),
        Some(BrandState::InUse)
    ));

    // ... uniqueness still enforced ...
    assert!(Module::branded::<AfterPoison, _>("again").is_err());

    // ... and release still works.
    drop(module);
    assert!(
        lock_brands()
            .get(&core::any::TypeId::of::<AfterPoison>())
            .is_none(),
        "the release must remove the key, not leave it InUse",
    );
    let _reclaimed = Module::branded::<AfterPoison, _>("again").expect("reclaim after release");
}

/// `branded_once` leaves the key present as `Retired` rather than removing it —
/// the state distinction the public API surfaces as `BrandInUse` vs
/// `BrandRetired`.
#[test]
fn retirement_leaves_the_key_behind() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct RetiredKey;
    impl ModuleBrand for RetiredKey {}

    let key = core::any::TypeId::of::<RetiredKey>();

    let module = Module::branded_once::<RetiredKey, _>("once").expect("claim");
    assert!(matches!(lock_brands().get(&key), Some(BrandState::InUse)));

    drop(module);
    assert!(matches!(lock_brands().get(&key), Some(BrandState::Retired)));
}

/// `Module::dynamic` is registry-exempt: sixteen live `DynBrand` modules leave
/// the registry with no `DynBrand` key at all.
#[test]
fn dyn_brand_never_reaches_the_registry() {
    let key = core::any::TypeId::of::<super::DynBrand>();
    let modules: Vec<_> = (0..16)
        .map(|i| Module::dynamic(format!("d{i}")).expect("create test module"))
        .collect();

    assert_eq!(modules.len(), 16);
    assert!(
        lock_brands().get(&key).is_none(),
        "DynBrand must never be registered",
    );
}

/// llvmkit-specific, no upstream counterpart. The closest constructor is
/// `llvm/include/llvm/IR/Module.h`'s `Module`. Rust handles retain an owner
/// tag across module drops. Exercise the last tags on a local counter so
/// the process-wide allocator remains available to concurrent tests.
#[test]
fn exhausted_module_identity_never_reissues_a_tag() {
    use super::{BrandError, BrandGuard, ModuleId, ModuleIdExhausted};
    use core::sync::atomic::AtomicU64;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct Claimed;
    impl ModuleBrand for Claimed {}
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    struct Unclaimed;
    impl ModuleBrand for Unclaimed {}

    let issued = AtomicU64::new(u64::MAX - 2);
    let (mut guard, id) = BrandGuard::<Claimed>::claim(&issued).expect("available brand");
    assert_eq!(id.as_u64(), u64::MAX - 1);
    assert!(matches!(
        BrandGuard::<Claimed>::claim(&issued),
        Err(BrandError::InUse { .. })
    ));
    guard.retire_on_drop = true;
    drop(guard);
    assert!(matches!(
        BrandGuard::<Claimed>::claim(&issued),
        Err(BrandError::Retired { .. })
    ));

    assert_eq!(
        ModuleId::fresh(&issued).expect("last identity").as_u64(),
        u64::MAX
    );
    assert_eq!(ModuleId::fresh(&issued), Err(ModuleIdExhausted));
    assert_eq!(ModuleId::fresh(&issued), Err(ModuleIdExhausted));
    assert!(matches!(
        BrandGuard::<Unclaimed>::claim(&issued),
        Err(BrandError::IdentityExhausted(ModuleIdExhausted))
    ));
    assert!(!lock_brands().contains_key(&core::any::TypeId::of::<Unclaimed>()));
}
