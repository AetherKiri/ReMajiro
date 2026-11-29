use super::*;
use std::collections::BTreeSet;
use std::path::Path;

fn variable(name: &str) -> (Scope, u32) {
    let scope = if name.starts_with('@') {
        Scope::Local
    } else {
        Scope::Global
    };
    (scope, crate::formats_crc32(name.as_bytes()))
}

// Each fixture describes one retail executable, its VM variables, calls and the
// original engine's result, PRNG state and checksum of all variables after each call.
fn check_fixture(fixture: &Path, text: &str) -> usize {
    let lines = text.lines();
    let mut rules = Rules::default();
    rules.install(fixture.to_owned());
    let mut vm = Vm::new();
    vm.rng_state = 7;
    let mut names = BTreeSet::new();
    let mut count = 0;
    for line in lines {
        let mut words = line.split_ascii_whitespace();
        match words.next().unwrap() {
            "v" => {
                let name = words.next().unwrap();
                let values: Vec<i32> = words.map(|n| n.parse().unwrap()).collect();
                let value = if name.contains("#@") {
                    let mut array = Value::int_array(1, [values.len() as u32, 1, 1]);
                    let ValueData::IntArray { cells, .. } =
                        Rc::make_mut(array.data.as_mut().unwrap())
                    else {
                        unreachable!()
                    };
                    for (cell, n) in cells.iter_mut().zip(values) {
                        *cell = Value::int(n);
                    }
                    array
                } else {
                    Value::int(values[0])
                };
                let (scope, key) = variable(name);
                vm.write_var(scope, key, usize::MAX, value);
                names.insert(name);
            }
            "c" => {
                let h = u32::from_str_radix(words.next().unwrap(), 16).unwrap();
                let expected: i32 = words.next().unwrap().parse().unwrap();
                let seed: u32 = words.next().unwrap().parse().unwrap();
                let checksum = u32::from_str_radix(words.next().unwrap(), 16).unwrap();
                let args: Vec<_> = words
                    .rev()
                    .map(|n| Value::int(n.parse().unwrap()))
                    .collect();
                let result = loop {
                    match rules.invoke(&mut vm, h, &args, 1, 0).unwrap_or_else(|e| {
                        panic!("{} call {count} {h:08x}: {e}", fixture.display())
                    }) {
                        Status::Done(n) => break n,
                        Status::Yield => continue,
                        Status::NoEdition => panic!("unrecognized edition {}", fixture.display()),
                    }
                };
                let mut state = crc32fast::Hasher::new();
                for &name in &names {
                    let (scope, key) = variable(name);
                    let value = vm.read_var(scope, key, usize::MAX).unwrap();
                    if let Some(ValueData::IntArray { cells, .. }) = value.data.as_deref() {
                        for v in cells {
                            state.update(&v.bits.to_le_bytes());
                        }
                    } else {
                        state.update(&value.bits.to_le_bytes());
                    }
                }
                assert_eq!(
                    (result, vm.rng_state, state.finalize()),
                    (expected, seed, checksum),
                    "{} call {count} {h:08x}",
                    fixture.display()
                );
                count += 1;
            }
            other => panic!("unknown fixture record {other}"),
        }
    }
    count
}

#[test]
#[ignore = "requires MAJIRO_TILE_EXECUTABLES pointing to original installations"]
fn retail_tile_rules_match_original() {
    let files = std::env::var_os("MAJIRO_TILE_EXECUTABLES")
        .expect("set MAJIRO_TILE_EXECUTABLES to the platform-delimited executable paths");
    let mut tested = 0;
    for path in std::env::split_paths(&files) {
        let (_, edition) = Memory::open(&path).unwrap();
        let vectors = match edition.checksum {
            0xb299e742 | 0xeda19095 => include_str!("vectors/newer.txt"),
            _ => include_str!("vectors/classic.txt"),
        };
        assert_eq!(check_fixture(&path, vectors), 81);
        tested += 1;
    }
    assert!(tested > 0);
}
