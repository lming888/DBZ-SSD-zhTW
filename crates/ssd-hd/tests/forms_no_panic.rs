//! The forms the save editor writes into a party record's unit id (`+01`: Goku `$3B`, Gohan `$3F`, Vegeta `$4B`, beside the
//! plain ones and Gohan's and Vegeta's story units) against the HD side's tables keyed by a unit: the conditions of the
//! pose variants read from the work RAM, and the unit names of the language packs. None of them may panic or come up
//! empty for these ids.

use ssd_hd::Conditions;

const PARTY_RECORDS: usize = 0x0B00;
const RECORD: usize = 0x20;
const FORMS: [u8; 9] = [0x00, 0x39, 0x3B, 0x09, 0x3F, 0x42, 0x50, 0x4A, 0x4B];

/// The 128 KiB of work RAM with `unit` in party record `slot` (a member in use) and a plain Goku in record 0 otherwise.
fn wram_with(slot: usize, unit: u8) -> Vec<u8> {
    let mut wram = vec![0_u8; 0x2_0000];
    wram[PARTY_RECORDS] = 0xC0;
    let at = PARTY_RECORDS + RECORD * slot;
    wram[at] = 0xC0;
    wram[at + 1] = unit;
    wram
}

#[test]
fn every_form_in_every_party_slot_reads_as_conditions_and_only_3b_is_super_saiyan_goku() {
    let plain = Conditions::of_work_ram(&wram_with(0, 0x00));
    let super_saiyan = Conditions::of_work_ram(&wram_with(0, 0x3B));
    assert_ne!(plain, super_saiyan, "3B is the Super Saiyan Goku of the pose variants");
    // 3F holds a condition of its own: Super Saiyan 2 Gohan's pictures (`art-override\super-gohan\`), not Goku's
    let super_saiyan_2_gohan = Conditions::of_work_ram(&wram_with(0, 0x3F));
    assert_ne!(plain, super_saiyan_2_gohan, "3F is the Super Saiyan 2 Gohan of the pose variants");
    assert_ne!(super_saiyan, super_saiyan_2_gohan, "3F is not Super Saiyan Goku");
    let mut checked = 0;
    for unit in FORMS {
        for slot in 0..9 {
            let conditions = Conditions::of_work_ram(&wram_with(slot, unit));
            let expected = match unit {
                0x3B => super_saiyan,
                0x3F => super_saiyan_2_gohan,
                _ => plain,
            };
            assert_eq!(conditions, expected, "unit {unit:02X} in slot {slot}");
            checked += 1;
        }
    }
    assert!(checked > 0, "no form was checked");
}

#[test]
fn both_language_packs_name_every_form() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../translations");
    let mut checked = 0;
    for (pack, names) in [
        (
            "zh-tw/zh-tw.tsv",
            [
                ("悟空", [0x00, 0x39, 0x3B]),
                ("悟飯", [0x09, 0x3F, 0x42]),
                ("達爾", [0x50, 0x4A, 0x4B]),
            ],
        ),
        (
            "zh-hk/zh-hk.tsv",
            [
                ("悟空", [0x00, 0x39, 0x3B]),
                ("悟飯", [0x09, 0x3F, 0x42]),
                ("比達", [0x50, 0x4A, 0x4B]),
            ],
        ),
    ] {
        let text = std::fs::read_to_string(format!("{root}/{pack}")).unwrap();
        for (name, units) in names {
            for unit in units {
                let key = format!("unit:0x{unit:02X}\t");
                let line = text.lines().find(|line| line.starts_with(&key));
                let found = line.and_then(|line| line.split('\t').nth(1));
                assert_eq!(found, Some(name), "{pack} unit {unit:02X}");
                checked += 1;
            }
        }
    }
    assert!(checked > 0, "no name was checked");
}
