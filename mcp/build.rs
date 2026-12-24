//! THE RELEASE THE DISPATCHER WAS BUILT FROM (`aoex --version`): the cohort
//! tag of its checkout, exported as `AO_RELEASE` — the one rule every family
//! binary is stamped by (command_spec::release).

fn main() {
    command_spec::release::stamp();
}
