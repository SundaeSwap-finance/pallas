use std::fs;
use std::path::PathBuf;

use builder_actions::build::build;
use builder_actions::outcome::Stop;

const HELD: &str = "
#![allow(unused)]

mod held {
    pub mod module {}
    pub trait Trait {
        type Type;
    }
    pub trait Defaults {
        const CONSTANT: u8 = 1;
        fn method() {}
    }
    pub enum Enum {
        Unit,
        Fields { field: u8 },
    }
    #[derive(Default)]
    pub struct Struct {
        pub field: u8,
        private_field: u8,
    }
    impl Struct {
        pub fn method(&self) {}
        fn private_method(&self) {}
    }
    pub fn function() {}
    fn private_function() {}
}

struct Local;
";

/// Statements that use an item [`HELD`] lacks, each with a part of the message
/// rustc gives.
const LACKING: [(&str, &str); 33] = [
    ("use held::absent;", "absent"),
    ("held::absent::function();", "absent"),
    ("held::absent();", "absent"),
    ("let _ = held::ABSENT;", "ABSENT"),
    ("let _: held::Absent;", "Absent"),
    ("let _ = held::Absent {};", "Absent"),
    ("impl held::Absent for Local {}", "Absent"),
    ("let held::Absent(_) = 1;", "Absent"),
    ("let _: <u8 as held::Trait>::Absent;", "Absent"),
    ("impl held::Defaults for Local { fn absent() {} }", "absent"),
    (
        "impl held::Defaults for Local { type Absent = u8; }",
        "Absent",
    ),
    (
        "impl held::Defaults for Local { const ABSENT: u8 = 1; }",
        "ABSENT",
    ),
    ("fn call<T: held::Trait>(_: T::Absent) {}", "Absent"),
    ("let _: held::Struct::Absent;", "ambiguous associated type"),
    ("held::Struct::default().absent();", "absent"),
    ("let _ = held::Enum::Absent;", "Absent"),
    ("let _ = held::Struct::default().absent;", "absent"),
    ("let _ = held::Struct::default().field.absent;", "u8"),
    (
        "let _ = held::Struct { absent: 1, ..Default::default() };",
        "absent",
    ),
    ("let _ = held::Enum::Fields { absent: 1 };", "absent"),
    (
        "let held::Struct { absent, .. } = Default::default();",
        "absent",
    ),
    ("impl held::Struct for Local {}", "Struct"),
    ("held::module();", "module"),
    ("match 1 { held::function => {} }", "function"),
    (
        "match held::Enum::Unit { held::Enum::Fields => {} _ => {} }",
        "Fields",
    ),
    ("let _: held::Enum::Unit;", "Unit"),
    ("let _ = held::module {};", "module"),
    ("let _: <Local as held::Defaults>::method;", "method"),
    ("let _ = held::Struct::default().method;", "method"),
    ("held::private_function();", "private_function"),
    (
        "let _ = held::Struct::default().private_field;",
        "private_field",
    ),
    (
        "held::Struct::default().private_method();",
        "private_method",
    ),
    (
        "let _ = held::Struct { field: 1, private_field: 1 };",
        "private_field",
    ),
];

fn package(name: &str, main: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let manifest = format!("[package]\nname = \"{name}\"\nedition = \"2024\"\n\n[workspace]\n");

    fs::create_dir_all(directory.join("src")).unwrap();
    fs::write(directory.join("Cargo.toml"), manifest).unwrap();
    fs::write(directory.join("src/main.rs"), main).unwrap();
    directory
}

#[test]
fn a_package_that_builds_gives_its_program() {
    let directory = package("complete-program", &format!("{HELD}fn main() {{}}"));

    assert!(build("complete-program", &directory).unwrap().exists());
}

#[test]
fn a_missing_item_is_a_gap_that_names_it() {
    let mut wrong = vec![];

    for (statement, message) in LACKING {
        let main = format!("{HELD}fn main() {{ {statement} }}");
        let result = build("missing-item", &package("missing-item", &main));

        if !matches!(&result, Err(Stop::Gap(reason)) if reason.contains(message)) {
            wrong.push(format!("{statement} {result:?}"));
        }
    }

    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn another_error_is_a_setup_failure_that_names_it() {
    let directory = package("other-error", "fn main() { let _: u8 = \"text\"; }");
    let result = build("other-error", &directory);

    assert!(
        matches!(&result, Err(Stop::Setup(reason)) if reason.contains("mismatched types")),
        "{result:?}"
    );
}
