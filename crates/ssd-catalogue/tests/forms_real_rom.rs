//! The forms of Goku, Gohan and Vegeta (a party record's unit id, `+01`) against the real game: what the battle reads of the
//! unit, and when the game copies the unit's row into the record. Measured on the built-in reference battle
//! (`ssd_game::scripts::battle_input`: Goku and Piccolo against a Saibaman), with record 0's unit written before or during
//! the fight. Found for the save editor's form row (v1.1):
//!
//! - the unit's defence factor (`unit_stats` byte 9) reaches the record's `+17` at every map set-up (`06:E837`, called by
//!   `00:8B97`: the end of a battle and the load of a save), through `06:E8EE`; with Gohan's `$3F` (factor 0) the divisor
//!   of the damage is 0 and an enemy's hit saturates at `$FFFFFF`;
//! - the class (byte 0) reaches `+1B` there too; the last fight's transformation (`05:8772`) waits on a class other than 6;
//! - Gohan's doubled attack factor (`05:BB9C`) and the friend-down bit (`05:A9E2`) go by the unit's category, not its id.
//!
//! Needs the game's ROM (`SSD_ROM_PATH`; the load test also a save, `SSD_SAVE_PATH`, a copy: never written):
//! `SSD_ROM_PATH=... SSD_SAVE_PATH=... cargo test -p ssd-catalogue --release --test forms_real_rom -- --ignored --nocapture`.

use ssd_catalogue::Catalogue;
use ssd_game::scripts::{BATTLE_FRAMES, battle_input};
use ssd_oracle::{Joypad, Machine, MemorySaveStore, NullAudio, StatusRegister, Stopped, Stops};
use ssd_save::SaveFile;

const WRAM: u32 = 0x7E_0000;
const PARTY: u32 = 0x7E_0B00;
const RECORD: u32 = 0x20;
const CALL: u32 = 0x7F_FE00;
/// Side record A (`$1400`, the party fighter whose turn it is or who is hit).
const SIDE_A: u32 = 0x7E_1400;
const ACTIVE_SIDE: u32 = 0x7E_14C2;
const DAMAGE: u32 = 0x7E_14CF;
/// The bits of the party fighters knocked out in this battle (`05:A9F0`).
const FRIEND_DOWN: u32 = 0x7E_14D2;
/// Bit 6: Gohan's attack factor doubles (`05:BBA3`).
const GOHAN_BOOST: u32 = 0x7E_14EA;
const GROUP: u32 = 0x7E_0EA3;
const BATTLE_PHASE: u32 = 0x7E_00AB;
/// `05:B801`, the damage of a hit (party to enemy or enemy to party), and `05:B9BD`, just after the damage is stored.
const DAMAGE_ENTRY: u32 = 0x05_B801;
const DAMAGE_STORED: u32 = 0x05_B9BD;
/// `05:A9E2`: a party fighter's knock-out (its category's bit goes to `$14D2`), and `05:A9F3`, after the store.
const PARTY_KO: u32 = 0x05_A9E2;
const PARTY_KO_STORED: u32 = 0x05_A9F3;
/// `05:A435`: the hit step, which applies the damage unless `$14CC` (the hit flag) is 0, a dodge.
const HIT_STEP: u32 = 0x05_A435;
const HIT_FLAG: u32 = 0x7E_14CC;
/// `06:E8EE`: copies `unit_stats` bytes 9 and 0 into `+17` and `+1B` of every party record in use.
const COPY_ROW: u32 = 0x06_E8EE;
/// The frame the tests write record 0's unit (the battle starts at about 4500).
const BEFORE_BATTLE: u64 = 3450;
/// The forms of the editor's list, then Gohan's and Vegeta's story units.
const FORMS: [u8; 9] = [0x00, 0x39, 0x3B, 0x09, 0x3F, 0x50, 0x4B, 0x42, 0x4A];
/// `unit_stats` (02:B214, at this offset of the ROM file) and its row length.
const UNIT_STATS: usize = 0x1_3214;
const UNIT_ROW: usize = 14;
/// The game's Continue of slot 1 (as `save_editor_real_rom.rs`).
const CONTINUE: &str =
    "1700 -\n4 start\n60 -\n4 right\n20 -\n4 start\n100 -\n4 a\n200 -\n8 a\n400 -\n";

fn rom() -> Vec<u8> {
    let path = std::env::var("SSD_ROM_PATH").expect("SSD_ROM_PATH");
    let bytes = std::fs::read(path).unwrap();
    let rom = ssd_rom::normalize(&bytes, None).unwrap();
    assert_eq!(ssd_rom::crc32(&rom.bytes), ssd_rom::CANONICAL_CRC32, "not the canonical ROM");
    rom.bytes
}

/// Byte `offset` of `unit`'s row of `unit_stats`.
fn row(rom: &[u8], unit: u8, offset: usize) -> u8 {
    rom[UNIT_STATS + UNIT_ROW * usize::from(unit) + offset]
}

fn byte(machine: &Machine, address: u32) -> u8 {
    machine.wram()[(address - WRAM) as usize]
}

fn word(machine: &Machine, address: u32) -> u16 {
    u16::from_le_bytes([byte(machine, address), byte(machine, address + 1)])
}

fn long(machine: &Machine, address: u32) -> u32 {
    u32::from(word(machine, address)) | u32::from(byte(machine, address + 2)) << 16
}

/// The reference battle from power-on to `frame`.
fn reference_to(rom: &[u8], frame: u64) -> Machine {
    let mut machine = Machine::new(rom.to_vec(), Box::new(MemorySaveStore::default())).unwrap();
    while machine.frame_count() < frame {
        let at = machine.frame_count();
        machine.run_frame(battle_input(at), &mut NullAudio).unwrap();
    }
    machine
}

/// Runs the reference battle's input until the CPU is about to run `address` (`true`), or to frame `until` (`false`).
fn run_to(machine: &mut Machine, address: u32, until: u64) -> bool {
    machine.set_breakpoint(address);
    let stops = Stops { frame_end: true, breakpoint: true, ..Stops::default() };
    let mut input = |frame: u64| battle_input(frame);
    let mut hit = false;
    while machine.frame_count() < until {
        if let Stopped::Breakpoint { .. } =
            machine.run(&stops, &mut input, &mut NullAudio, 1).unwrap()
        {
            hit = true;
            break;
        }
    }
    machine.clear_breakpoint(address);
    hit
}

/// The return address of the `JSL` that entered the routine the CPU is in (nothing pushed since).
fn caller(machine: &Machine) -> u32 {
    let s = usize::from(machine.cpu_registers().s);
    let w = machine.wram();
    (u32::from(w[s + 3]) << 16 | u32::from(w[s + 2]) << 8 | u32::from(w[s + 1])) + 1
}

/// Runs the game's routine at `entry` as a subroutine from an instruction boundary, to its return.
fn call(machine: &mut Machine, entry: u32) {
    let input = &mut |_frame: u64| Joypad::default();
    let stops = Stops { instructions: Some(1), ..Stops::default() };
    assert!(matches!(
        machine.run(&stops, input, &mut NullAudio, 4).unwrap(),
        Stopped::Instructions
    ));
    let jsl = [0x22, entry as u8, (entry >> 8) as u8, (entry >> 16) as u8];
    machine.write_wram(CALL, &jsl).unwrap();
    let mut registers = machine.cpu_registers();
    registers.pbr = (CALL >> 16) as u8;
    registers.pc = (CALL & 0xFFFF) as u16;
    registers.dbr = 0;
    registers.d = 0;
    registers.p = StatusRegister::from(0x24);
    machine.set_cpu_registers(registers);
    machine.set_breakpoint(CALL + 4);
    let stops = Stops { frame_end: true, breakpoint: true, ..Stops::default() };
    for _ in 0..4 {
        if matches!(
            machine.run(&stops, input, &mut NullAudio, 1).unwrap(),
            Stopped::Breakpoint { .. }
        ) {
            machine.clear_breakpoint(CALL + 4);
            return;
        }
    }
    panic!("${entry:06X} did not return");
}

/// The reference battle at the Saibaman's first hit on record 0 (unit `$09`), at the entry of the damage.
fn enemy_hit_on_record_0(rom: &[u8]) -> Machine {
    let mut machine = reference_to(rom, BEFORE_BATTLE);
    machine.write_wram(PARTY + 1, &[0x09]).unwrap();
    while run_to(&mut machine, DAMAGE_ENTRY, BATTLE_FRAMES) {
        if byte(&machine, ACTIVE_SIDE) & 1 == 1 && byte(&machine, SIDE_A + 1) == 0x09 {
            return machine;
        }
    }
    panic!("the Saibaman never hits record 0");
}

/// The damage of the hit at `at` with side record A's unit `unit` and defence factor `factor`.
fn hit_with(at: &Machine, unit: u8, factor: u8) -> (Machine, u32) {
    let mut machine = at.snapshot();
    machine.write_wram(SIDE_A + 1, &[unit]).unwrap();
    machine.write_wram(PARTY + 1, &[unit]).unwrap();
    machine.write_wram(SIDE_A + 0x17, &[factor]).unwrap();
    assert!(run_to(&mut machine, DAMAGE_STORED, BATTLE_FRAMES + 600), "the damage is stored");
    let damage = long(&machine, DAMAGE);
    (machine, damage)
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn the_same_enemy_hit_goes_by_the_defence_factor_and_gohans_3f_factor_kills_at_once() {
    let rom = rom();
    let at = enemy_hit_on_record_0(&rom);
    println!("the Saibaman's hit at frame {}", at.frame_count());
    let max_hp = word(&at, SIDE_A + 0x0A);
    let (_, base) = hit_with(&at, 0x09, 0x1E);
    assert_eq!(base, 6, "the reference hit on a factor of 30");
    let mut checked = 0;
    for unit in FORMS {
        // The unit alone (the record's factor left at 30): the base's damage.
        let (_, same) = hit_with(&at, unit, 0x1E);
        assert_eq!(same, base, "unit {unit:02X} with the factor 30");
        // With the factor the game copies from the unit's row.
        let factor = row(&rom, unit, 9);
        let (mut machine, damage) = hit_with(&at, unit, factor);
        println!(
            "unit {unit:02X}: factor {factor:#04X}, damage {damage} (base {base}, max HP {max_hp})"
        );
        match unit {
            0x3F => {
                assert_eq!(factor, 0);
                assert_eq!(damage, 0xFF_FFFF, "a divisor of 0 saturates");
                assert!(damage >= 2 * base && damage >= u32::from(max_hp));
                assert!(
                    run_to(&mut machine, PARTY_KO, BATTLE_FRAMES + 900),
                    "the hit knocks him out"
                );
            }
            0x4B => assert_eq!((factor, damage), (0x32, 3), "a factor of 50"),
            _ => assert_eq!((factor, damage), (0x1E, base)),
        }
        checked += 1;
    }
    assert!(checked > 0, "no unit was checked");
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn a_knocked_out_gohan_or_vegeta_sets_his_friend_down_bit_in_every_form() {
    let rom = rom();
    let at = enemy_hit_on_record_0(&rom);
    assert_eq!(byte(&at, FRIEND_DOWN), 0, "nobody is down before");
    let mut checked = 0;
    for unit in FORMS {
        let (mut machine, _) = hit_with(&at, unit, 0);
        // The dodge is the random generator's, which the units' animations draw from differently: make it a hit.
        assert!(
            run_to(&mut machine, HIT_STEP, BATTLE_FRAMES + 900),
            "unit {unit:02X}: the hit step"
        );
        machine.write_wram(HIT_FLAG, &[1]).unwrap();
        assert!(
            run_to(&mut machine, PARTY_KO_STORED, BATTLE_FRAMES + 900),
            "unit {unit:02X} is knocked out"
        );
        let expected = match unit {
            0x09 | 0x3F | 0x42 => 1, // category 9, Gohan (05:AA0B[0])
            0x50 | 0x4B | 0x4A => 4, // category 15, Vegeta (05:AA0B[2])
            _ => 0,                  // Goku's category 0 has no bit
        };
        assert_eq!(byte(&machine, FRIEND_DOWN), expected, "unit {unit:02X}");
        checked += 1;
    }
    assert!(checked > 0, "no unit was checked");
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn gohans_doubled_attack_factor_holds_in_every_gohan_form() {
    let rom = rom();
    let mut at = reference_to(&rom, BEFORE_BATTLE);
    at.write_wram(PARTY + 1, &[0x09]).unwrap();
    assert!(run_to(&mut at, DAMAGE_ENTRY, BATTLE_FRAMES));
    assert_eq!(byte(&at, ACTIVE_SIDE) & 1, 0, "record 0 attacks first");
    let boost = byte(&at, GOHAN_BOOST);
    let mut checked = 0;
    for (unit, doubled) in [(0x09, true), (0x42, true), (0x3F, true), (0x00, false)] {
        let mut damage = [0; 2];
        for (on, slot) in [false, true].into_iter().zip(&mut damage) {
            let mut machine = at.snapshot();
            machine.write_wram(SIDE_A + 1, &[unit]).unwrap();
            let bits = if on { boost | 0x40 } else { boost & !0x40 };
            machine.write_wram(GOHAN_BOOST, &[bits]).unwrap();
            assert!(run_to(&mut machine, DAMAGE_STORED, BATTLE_FRAMES));
            *slot = long(&machine, DAMAGE);
        }
        println!("unit {unit:02X}: {} without, {} with $14EA bit 6", damage[0], damage[1]);
        assert_eq!(damage[0], 19, "unit {unit:02X}: the plain attack's factor is the record's +1E");
        assert_eq!(damage[1], if doubled { 38 } else { 19 }, "unit {unit:02X}");
        checked += 1;
    }
    assert!(checked > 0, "no unit was checked");
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn the_end_of_a_battle_copies_the_units_defence_factor_and_class_into_the_party_record() {
    let rom = rom();
    let base = reference_to(&rom, BEFORE_BATTLE);
    let mut checked = 0;
    for unit in FORMS {
        let mut machine = base.snapshot();
        machine.write_wram(PARTY + 1, &[unit]).unwrap();
        assert!(run_to(&mut machine, COPY_ROW, 12_000), "unit {unit:02X}: the copy runs");
        assert_eq!(caller(&machine), 0x06_E860, "from the map set-up (06:E85C)");
        // Through the battle the record kept the bytes it had.
        assert_eq!((byte(&machine, PARTY + 0x17), byte(&machine, PARTY + 0x1B)), (0x1E, 0x01));
        let at = machine.frame_count();
        while machine.frame_count() < at + 30 {
            let frame = machine.frame_count();
            machine.run_frame(battle_input(frame), &mut NullAudio).unwrap();
        }
        let flags = byte(&machine, PARTY);
        let (factor, class) = (byte(&machine, PARTY + 0x17), byte(&machine, PARTY + 0x1B));
        println!(
            "unit {unit:02X}: copied at frame {at}; flags {flags:02X} +17 {factor:02X} +1B {class:02X}"
        );
        assert_eq!(factor, row(&rom, unit, 9), "unit {unit:02X}: +17 is the row's byte 9");
        assert_eq!(class, row(&rom, unit, 0), "unit {unit:02X}: +1B is the row's byte 0");
        let kept = if unit == 0x4A { 0x00 } else { 0xC0 };
        assert_eq!(flags, kept, "unit {unit:02X}: a 4A record leaves the party (06:E8D2)");
        checked += 1;
    }
    assert!(checked > 0, "no unit was checked");
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn a_loaded_save_takes_the_defence_factor_and_class_of_each_members_unit() {
    let rom = rom();
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    let original = std::fs::read(path).unwrap();
    let mut checked = 0;
    for (character, unit) in [(0_u8, 0x3B_u8), (1, 0x3F), (1, 0x42), (7, 0x4B)] {
        let mut file = SaveFile::from_bytes(&original).unwrap();
        let mut slot = file.slot(0).unwrap();
        if !slot.party().contains(&character) {
            continue;
        }
        let mut record = slot.record(character).unwrap();
        record.set_unit_id(unit);
        record.0[0x17] = 0x1E;
        record.0[0x1B] = 0x01;
        slot.set_record(character, &record).unwrap();
        file.set_slot(0, &slot).unwrap();
        let mut saves = MemorySaveStore::default();
        saves.0.insert("sav".to_owned(), file.as_bytes().to_vec());
        let mut machine = Machine::new(rom.clone(), Box::new(saves)).unwrap();
        for pad in ssd_game::scripts::parse_timeline(CONTINUE).unwrap() {
            machine.run_frame(pad, &mut NullAudio).unwrap();
        }
        let at = (0..9)
            .map(|slot| PARTY + slot * RECORD)
            .find(|&at| byte(&machine, at) >= 0xC0 && byte(&machine, at + 0x1C) == character)
            .expect("the member is in the loaded party");
        let (factor, class) = (byte(&machine, at + 0x17), byte(&machine, at + 0x1B));
        println!(
            "character {character} unit {unit:02X}: loaded with +17 {factor:02X} +1B {class:02X}"
        );
        assert_eq!(byte(&machine, at + 1), unit);
        assert_eq!(factor, row(&rom, unit, 9), "unit {unit:02X}");
        assert_eq!(class, row(&rom, unit, 0), "unit {unit:02X}");
        checked += 1;
    }
    assert!(checked > 0, "the save's slot 1 has none of Goku, Gohan and Vegeta");
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn the_last_fights_transformation_waits_on_a_class_other_than_6_and_rebuilds_goku_at_level_48() {
    let rom = rom();
    let mut at = reference_to(&rom, BEFORE_BATTLE);
    assert!(run_to(&mut at, DAMAGE_ENTRY, BATTLE_FRAMES));
    let mut checked = 0;
    // 05:8772 (the tail of battle phase 2): group $56, the acting fighter of category 0 at level 47 or more whose +1B is
    // not 6, a friend down.
    for (group, class, transforms) in
        [(0x56_u8, 1_u8, true), (0x56, 0, true), (0x56, 6, false), (0x03, 1, false)]
    {
        let mut machine = at.snapshot();
        machine.write_wram(GROUP, &[group]).unwrap();
        machine.write_wram(ACTIVE_SIDE, &[0]).unwrap();
        machine.write_wram(SIDE_A + 1, &[0x3B]).unwrap();
        machine.write_wram(SIDE_A + 2, &[47]).unwrap();
        machine.write_wram(SIDE_A + 0x1B, &[class]).unwrap();
        machine.write_wram(FRIEND_DOWN, &[1]).unwrap();
        machine.write_wram(BATTLE_PHASE, &[2]).unwrap();
        call(&mut machine, 0x05_8772);
        let phase = byte(&machine, BATTLE_PHASE);
        println!("group {group:02X} +1B {class}: battle phase {phase:02X}");
        assert_eq!(phase == 0x1A, transforms, "group {group:02X} +1B {class}");
        checked += 1;
    }
    assert!(checked > 0, "no case was checked");
    // Phase $1A's 03:8683 rebuilds Goku (record 0 here) whatever his +1B: unit 3B, level 48, the row's figures.
    let mut machine = at.snapshot();
    machine.write_wram(PARTY + 1, &[0x3B]).unwrap();
    machine.write_wram(PARTY + 2, &[47]).unwrap();
    machine.write_wram(PARTY + 0x1B, &[1]).unwrap();
    machine.write_wram(GROUP, &[0x56]).unwrap();
    machine.write_wram(0x7E_01BB, &[0]).unwrap();
    machine.write_wram(0x7E_0D9A, &[9]).unwrap();
    call(&mut machine, 0x03_8683);
    assert_eq!((byte(&machine, PARTY + 1), byte(&machine, PARTY + 2)), (0x3B, 48));
    assert_eq!(long(&machine, PARTY + 7), 4_999_999, "BP assigned, not added");
    assert_eq!((word(&machine, PARTY + 3), word(&machine, PARTY + 0x0A)), (800, 800));
    assert_eq!(byte(&machine, PARTY + 0x1B), 6);
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn the_catalogue_has_every_form_and_the_story_units_differ_from_the_plain_ones_where_measured() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let mut checked = 0;
    for (unit, name, class, factor) in [
        (0x00_u8, "Goku", 1_u8, 0x1E_u8),
        (0x39, "Goku", 0, 0x1E),
        (0x3B, "Goku", 6, 0x1E),
        (0x09, "Gohan", 2, 0x1E),
        (0x3F, "Gohan", 6, 0x00),
        (0x42, "Gohan", 3, 0x1E),
        (0x50, "Vegeta", 3, 0x1E),
        (0x4B, "Vegeta", 6, 0x32),
        (0x4A, "Vegeta", 3, 0x1E),
    ] {
        let enemy = &catalogue.enemies[usize::from(unit)];
        assert_eq!(enemy.name.trimmed(), name, "unit {unit:02X}");
        assert_eq!((enemy.unknown_00, enemy.unknown_09), (class, factor), "unit {unit:02X}");
        assert!(!labels.status.techniques[usize::from(unit)].is_empty(), "unit {unit:02X}");
        checked += 1;
    }
    assert!(checked > 0, "no unit was checked");
    // 42 is 09 with class 3 and one other byte, the attribute of an empty slot; 4A has 50's list (and a stats row of its
    // own, the Vegeta object's).
    let commands = |unit: usize| &catalogue.enemies[unit].commands;
    let differ: Vec<usize> =
        (0..commands(0x09).len()).filter(|&i| commands(0x09)[i] != commands(0x42)[i]).collect();
    assert_eq!(differ, [9], "the attribute byte of the fourth (empty) slot");
    assert_eq!(commands(0x50), commands(0x4A));
    assert_eq!(labels.status.techniques[0x09], labels.status.techniques[0x42]);
    assert_eq!(labels.status.techniques[0x50], labels.status.techniques[0x4A]);
}

// ---- Gohan's Super Saiyan 2 (`$3F`) against his normal form (`$09`): his moves, and the readers of the defence factor
// (found for the save editor's preview of `$3F`, v1.1 task 6A).

/// The commands of a unit's list (`docs/re/data/kaioken-bp.md`, section 3): the command id, the attribute byte and the
/// attack factor K of each slot.
fn command_slots(commands: &[u8]) -> Vec<(u8, u8, u8)> {
    let n = usize::from(commands[0]);
    (0..n).map(|j| (commands[1 + j], commands[1 + n + j], commands[1 + 2 * n + 2 * j])).collect()
}

/// Energy Wave (`$39`) and Masenko (`$11`), Gohan's two special moves, and the plain attack (`$00`).
const PLAIN_ATTACK: u8 = 0x00;
const ENERGY_WAVE: u8 = 0x39;
const MASENKO: u8 = 0x11;

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn gohans_3f_has_the_moves_of_his_09_with_bigger_attack_factors() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let plain = command_slots(&catalogue.enemies[0x09].commands);
    let super_2 = command_slots(&catalogue.enemies[0x3F].commands);
    println!("09: {plain:02X?}\n3F: {super_2:02X?}");
    let ids = |slots: &[(u8, u8, u8)]| slots.iter().map(|s| s.0).collect::<Vec<_>>();
    let factors = |slots: &[(u8, u8, u8)]| slots.iter().map(|s| s.2).collect::<Vec<_>>();
    // Slots 2 and 3 are blank lines ($FF): the menu lists Energy Wave and Masenko.
    assert_eq!(ids(&plain), [PLAIN_ATTACK, ENERGY_WAVE, 0xFF, 0xFF, MASENKO]);
    assert_eq!(ids(&super_2), ids(&plain), "the same moves, Masenko too");
    assert_eq!(factors(&plain), [4, 10, 12, 24, 30]);
    assert_eq!(factors(&super_2), [8, 12, 14, 30, 60]);
    let costs: Vec<u8> = [ENERGY_WAVE, MASENKO]
        .iter()
        .map(|&id| catalogue.attacks[usize::from(id)].ki_cost)
        .collect();
    assert_eq!(costs, [4, 15], "the KI the moves cost, the same in both forms");
}

/// The battle menu's choice of a special move for record 0 in the reference battle, from frame 4740 (record 0's line
/// of the command screen): A (record 0), Right twice (the third card of the reference hand, symbol 5: the card that
/// opens the move list, `01:9C4A`), A (the move list, menu step 5), Down `downs` times, A (`03:876C`), A (the target).
const MOVE_MENU_FROM: u64 = 4740;

fn move_menu(downs: usize) -> Vec<Joypad> {
    let mut text = String::from("20 -\n4 a\n40 -\n4 right\n16 -\n4 right\n16 -\n4 a\n40 -\n");
    for _ in 0..downs {
        text.push_str("4 down\n20 -\n");
    }
    text.push_str("4 a\n40 -\n");
    ssd_game::scripts::parse_timeline(&text).unwrap()
}

/// The reference battle's input, with `menu` (when given) from [`MOVE_MENU_FROM`] on.
fn with_menu(menu: Option<&[Joypad]>, frame: u64) -> Joypad {
    match menu {
        Some(pads) if frame >= MOVE_MENU_FROM => usize::try_from(frame - MOVE_MENU_FROM)
            .ok()
            .and_then(|at| pads.get(at))
            .copied()
            .unwrap_or_else(|| battle_input(frame)),
        _ => battle_input(frame),
    }
}

/// [`run_to`] with the input of [`with_menu`].
fn run_to_with(machine: &mut Machine, address: u32, until: u64, menu: Option<&[Joypad]>) -> bool {
    machine.set_breakpoint(address);
    let stops = Stops { frame_end: true, breakpoint: true, ..Stops::default() };
    let mut input = |frame: u64| with_menu(menu, frame);
    let mut hit = false;
    while machine.frame_count() < until {
        if let Stopped::Breakpoint { .. } =
            machine.run(&stops, &mut input, &mut NullAudio, 1).unwrap()
        {
            hit = true;
            break;
        }
    }
    machine.clear_breakpoint(address);
    hit
}

/// Record 0 of the reference battle made `unit` before the battle, with the unit's class, the factor of 30 (what the
/// enhanced mode's fix gives `$3F`, plan R8) and 48 KI (Masenko costs 15; the reference Goku has 12).
fn record_0_as(rom: &[u8], unit: u8) -> Machine {
    let mut machine = reference_to(rom, BEFORE_BATTLE);
    machine.write_wram(PARTY + 1, &[unit]).unwrap();
    machine.write_wram(PARTY + 0x1B, &[row(rom, unit, 0)]).unwrap();
    machine.write_wram(PARTY + 0x17, &[0x1E]).unwrap();
    machine.write_wram(PARTY + 5, &[0x30, 0]).unwrap();
    machine.write_wram(PARTY + 0x0C, &[0x30, 0]).unwrap();
    machine
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn gohan_in_3f_and_in_09_uses_each_of_his_moves_from_the_battle_menu_and_the_battle_ends() {
    let rom = rom();
    let mut damage = std::collections::BTreeMap::new();
    let mut checked = 0;
    for unit in [0x09_u8, 0x3F] {
        for (command, menu) in
            [(PLAIN_ATTACK, None), (ENERGY_WAVE, Some(move_menu(0))), (MASENKO, Some(move_menu(1)))]
        {
            let menu = menu.as_deref();
            let mut machine = record_0_as(&rom, unit);
            // Record 0's first hit on the Saibaman.
            let mut hit = None;
            while run_to_with(&mut machine, DAMAGE_STORED, BATTLE_FRAMES, menu) {
                if byte(&machine, ACTIVE_SIDE) & 1 == 0 && byte(&machine, SIDE_A + 1) == unit {
                    hit = Some((
                        machine.frame_count(),
                        long(&machine, DAMAGE),
                        byte(&machine, PARTY + 0x12),
                        byte(&machine, PARTY + 0x1E),
                        byte(&machine, ACTIVE_SIDE),
                    ));
                    break;
                }
            }
            let (at, dealt, chosen, factor, side) =
                hit.unwrap_or_else(|| panic!("unit {unit:02X} command {command:02X}: no hit"));
            let ki = word(&machine, PARTY + 5);
            // Not a halt: the battle ends and the map set-up runs (plan R6).
            assert!(
                run_to_with(&mut machine, COPY_ROW, 12_000, menu),
                "unit {unit:02X} command {command:02X}: the battle ends"
            );
            assert_eq!(caller(&machine), 0x06_E860, "from the map set-up (06:E85C)");
            println!(
                "unit {unit:02X} command {command:02X}: hit at frame {at}, command {chosen:02X}, K {factor}, $14C2 \
                 {side:02X}, damage {dealt}, KI {ki}; battle over at frame {}",
                machine.frame_count()
            );
            // The record's command and K at the hit. Energy Wave is chosen as `$39` (slot 1) and hits as `$0A` with the
            // K of slot 3 (a blank line of the menu), in both forms; Masenko is `$11` with the K of its slot.
            let list = command_slots(
                &Catalogue::from_rom(&rom).unwrap().enemies[usize::from(unit)].commands,
            );
            let expected = match command {
                ENERGY_WAVE => (0x0A, list[3].2),
                _ => (command, list.iter().find(|s| s.0 == command).unwrap().2),
            };
            assert_eq!((chosen, factor), expected, "unit {unit:02X} command {command:02X}");
            assert!(
                dealt > 0 && dealt < 0xFF_FFFF,
                "unit {unit:02X} command {command:02X}: {dealt}"
            );
            damage.insert((unit, command), dealt);
            checked += 1;
        }
    }
    assert!(checked > 0, "no move was checked");
    for command in [PLAIN_ATTACK, ENERGY_WAVE, MASENKO] {
        assert!(
            damage[&(0x3F, command)] > damage[&(0x09, command)],
            "command {command:02X}: 3F hits harder"
        );
    }
}

/// The instructions that read `unit_stats` byte 9 (`02:B21D`, the defence factor) with `LDA $02B21D,X` (a scan of the
/// ROM for `BF 1D B2 02`; `docs/re/data/tables.md` row 9), and where each stores it.
const FACTOR_READERS: [u32; 6] = [
    0x00_8ABB, // 00:8A69, characters 8 and up (row id + 26): party +17
    0x01_F75F, // 01:F719, the enemies' battle records: $0E17
    0x03_8673, // 03:85F0, the forms' builder (Goku at the last fight, Piccolo by effect $66): party +17
    0x03_B258, // 03:B203, a new member's record (unit from 00:8AE5 by character): party +17
    0x03_BD39, // 03:BCF2, the records of units $23 and $24: party +17
    0x06_E909, // 06:E8EE, every map set-up (a load, the end of a battle): party +17
];

/// Runs `input` from the machine's frame to `until`, stopping at every [`FACTOR_READERS`] instruction: the reader and the
/// unit whose row it reads (`X` / 14).
fn factor_reads(
    machine: &mut Machine,
    until: u64,
    input: &mut dyn FnMut(u64) -> Joypad,
) -> Vec<(u32, u8)> {
    for at in FACTOR_READERS {
        machine.set_breakpoint(at);
    }
    let stops = Stops { frame_end: true, breakpoint: true, ..Stops::default() };
    let step = Stops { instructions: Some(1), ..Stops::default() };
    let mut reads = Vec::new();
    while machine.frame_count() < until {
        if let Stopped::Breakpoint { .. } = machine.run(&stops, input, &mut NullAudio, 1).unwrap() {
            let registers = machine.cpu_registers();
            let pc = u32::from(registers.pbr) << 16 | u32::from(registers.pc);
            reads.push((pc, (registers.x / UNIT_ROW as u16) as u8));
            machine.run(&step, input, &mut NullAudio, 1).unwrap();
        }
    }
    for at in FACTOR_READERS {
        machine.clear_breakpoint(at);
    }
    reads
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn a_3f_record_has_its_defence_factor_read_only_at_06_e909_on_load_and_at_the_end_of_a_battle() {
    let rom = rom();
    let mut checked = 0;
    // The end of the reference battle with record 0 made 3F.
    let mut machine = record_0_as(&rom, 0x3F);
    let mut input = |frame: u64| battle_input(frame);
    let reads = factor_reads(&mut machine, 9_000, &mut input);
    println!("the reference battle, record 0 in 3F: {reads:02X?}");
    let of_3f: Vec<u32> = reads.iter().filter(|r| r.1 == 0x3F).map(|r| r.0).collect();
    assert!(!of_3f.is_empty(), "the factor of 3F is read at the end of the battle");
    assert!(of_3f.iter().all(|&pc| pc == 0x06_E909), "{reads:02X?}");
    checked += of_3f.len();
    // The game's Continue of a save whose Gohan is 3F.
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    let mut file = SaveFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut slot = file.slot(0).unwrap();
    if slot.party().contains(&1) {
        let mut record = slot.record(1).unwrap();
        record.set_unit_id(0x3F);
        slot.set_record(1, &record).unwrap();
        file.set_slot(0, &slot).unwrap();
        let mut saves = MemorySaveStore::default();
        saves.0.insert("sav".to_owned(), file.as_bytes().to_vec());
        let mut machine = Machine::new(rom.clone(), Box::new(saves)).unwrap();
        let pads = ssd_game::scripts::parse_timeline(CONTINUE).unwrap();
        let end = pads.len() as u64;
        let mut input = |frame: u64| pads.get(frame as usize).copied().unwrap_or_default();
        let reads = factor_reads(&mut machine, end, &mut input);
        println!("Continue, Gohan in 3F: {reads:02X?}");
        let of_3f: Vec<u32> = reads.iter().filter(|r| r.1 == 0x3F).map(|r| r.0).collect();
        assert!(!of_3f.is_empty(), "the factor of 3F is read on the load");
        assert!(of_3f.iter().all(|&pc| pc == 0x06_E909), "{reads:02X?}");
        checked += of_3f.len();
    }
    assert!(checked > 0, "no read of 3F's factor was seen");
}
