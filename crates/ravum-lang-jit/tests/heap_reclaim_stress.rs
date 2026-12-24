//! The same programs, collecting at every allocating instruction: a root that
//! an engine forgets faults here. One test only: it sets the process
//! environment.

mod reclaim;

#[test]
fn every_root_survives_a_collection_at_every_allocation() {
    std::env::set_var(ravum_lang_ir::heap::GC_STRESS_ENV, "1");
    reclaim::check_all();
}
