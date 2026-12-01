//! The Enhanced mode's fix of Gohan's Super Saiyan 2 (unit `$3F`) against the real game (v1.1, Task 6B): its `unit_stats` row
//! has a defence factor (byte 9) of 0, which the map set-up (`06:E8EE`, at every load and the end of every battle) copies into
//! the party record's `+17` at `06:E909`; the damage an enemy deals divides by it, so the first hit saturates at 16 777 215.
//! The Enhanced mode gives `$3F` the factor of the normal Gohan (`$09`, 30) there, with no pack; Classic keeps the original.
//!
//! Two worlds: Classic, the plain machine, and Enhanced, the machine with the cheats' wrappers and the redirectors of the packs
//! installed and no pack (what `ssd-app` runs in the Enhanced mode, `ensure_cheats`). The cases go through the game's own
//! code: the Continue of a save (`SSD_SAVE_PATH`, read, never written) and the built-in reference battle
//! (`ssd_game::scripts::battle_input`: Goku and Piccolo against a Saibaman), as `ssd-catalogue`'s `forms_real_rom.rs` does.
//!
//! Needs the game's ROM and a save whose slot 1 has Gohan in the party (`nail-porunga.sav`):
//! `SSD_ROM_PATH=... SSD_SAVE_PATH=... cargo test -p ssd-game --release --test forms_fix_real_rom -- --ignored --nocapture`.

use ssd_game::scripts::{BATTLE_FRAMES, battle_input, parse_timeline};
use ssd_oracle::{HookTable, Machine, MemorySaveStore, NullAudio, Stopped, Stops};
use ssd_save::SaveFile;

const WRAM: u32 = 0x7E_0000;
const PARTY: u32 = 0x7E_0B00;
const RECORD: u32 = 0x20;
const PARTY_SLOTS: u32 = 9;
/// Side record A (the party fighter of the turn), the side that acts, and the damage of the turn (24 bits).
const SIDE_A: u32 = 0x7E_1400;
const ACTIVE_SIDE: u32 = 0x7E_14C2;
const DAMAGE: u32 = 0x7E_14CF;
/// The entry of the damage (`05:B801`) and the store of its result (`05:B9BD`).
const DAMAGE_ENTRY: u32 = 0x05_B801;
const DAMAGE_STORED: u32 = 0x05_B9BD;
/// The map set-up's copy of each member's unit row (`06:E8EE`), and the return address of its call from `06:E85C`.
const COPY_ROW: u32 = 0x06_E8EE;
const COPY_ROW_RETURN: u32 = 0x06_E860;
/// The load the fix replaces: `LDA $02B21D,X`, byte 9 of the row (`X` = unit * 14), and the `STA $0B17,Y` after it.
const FIX_KEY: u32 = 0x06_E909;
/// The frame the battle cases write record 0's unit (the battle starts at about 4500).
const BEFORE_BATTLE: u64 = 3450;
/// `unit_stats` (`02:B214`, at this offset of the ROM file) and its row length.
const UNIT_STATS: usize = 0x1_3214;
const UNIT_ROW: usize = 14;
/// The game's Continue of slot 1 (as `forms_real_rom.rs`).
const CONTINUE: &str =
    "1700 -\n4 start\n60 -\n4 right\n20 -\n4 start\n100 -\n4 a\n200 -\n8 a\n400 -\n";

const GOHAN: u8 = 1;
const NORMAL_GOHAN: u8 = 0x09;
const SUPER_SAIYAN_2_GOHAN: u8 = 0x3F;
/// The normal Gohan's defence factor, which the fix gives `$3F`.
const NORMAL_FACTOR: u8 = 0x1E;
/// The class (`unit_stats` byte 0) of `$3F`.
const SUPER_SAIYAN_2_CLASS: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The plain machine: no hooks.
    Classic,
    /// The cheats' wrappers and the redirectors installed, no pack.
    Enhanced,
}

fn rom() -> Vec<u8> {
    let path = std::env::var("SSD_ROM_PATH").expect("SSD_ROM_PATH");
    let bytes = std::fs::read(path).unwrap();
    let rom = ssd_rom::normalize(&bytes, None).unwrap();
    assert_eq!(ssd_rom::crc32(&rom.bytes), ssd_rom::CANONICAL_CRC32, "not the canonical ROM");
    rom.bytes
}

fn save() -> Vec<u8> {
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    std::fs::read(path).unwrap()
}

/// Byte `offset` of `unit`'s row of `unit_stats`.
fn row(rom: &[u8], unit: u8, offset: usize) -> u8 {
    rom[UNIT_STATS + UNIT_ROW * usize::from(unit) + offset]
}

fn byte(machine: &Machine, address: u32) -> u8 {
    machine.wram()[(address - WRAM) as usize]
}

fn long(machine: &Machine, address: u32) -> u32 {
    u32::from(byte(machine, address))
        | u32::from(byte(machine, address + 1)) << 8
        | u32::from(byte(machine, address + 2)) << 16
}

/// A powered-on machine of `mode`, with `sram` as its battery save.
fn machine(rom: &[u8], mode: Mode, sram: Option<Vec<u8>>) -> Machine {
    let mut saves = MemorySaveStore::default();
    if let Some(sram) = sram {
        saves.0.insert("sav".to_owned(), sram);
    }
    let mut machine = Machine::new(rom.to_vec(), Box::new(saves)).unwrap();
    if mode == Mode::Enhanced {
        let mut table = HookTable::new();
        ssd_game::cheats::install(&mut table);
        ssd_game::mods::install(&mut table);
        machine.set_hook_table(Some(table));
    }
    machine
}

/// The save with slot 1's Gohan made `unit`, his `+17` and `+1B` set to 0 (so what the load leaves there is the game's).
/// `None` when the slot's party has no Gohan.
fn save_with_gohan_as(original: &[u8], unit: u8) -> Option<Vec<u8>> {
    let mut file = SaveFile::from_bytes(original).unwrap();
    let mut slot = file.slot(0).unwrap();
    if !slot.party().contains(&GOHAN) {
        return None;
    }
    let mut record = slot.record(GOHAN).unwrap();
    record.set_unit_id(unit);
    record.0[0x17] = 0;
    record.0[0x1B] = 0;
    slot.set_record(GOHAN, &record).unwrap();
    file.set_slot(0, &slot).unwrap();
    Some(file.as_bytes().to_vec())
}

/// The game's Continue of `sram`'s slot 1 in `mode`.
fn continued(rom: &[u8], mode: Mode, sram: Vec<u8>) -> Machine {
    let mut machine = machine(rom, mode, Some(sram));
    for pad in parse_timeline(CONTINUE).unwrap() {
        machine.run_frame(pad, &mut NullAudio).unwrap();
    }
    machine
}

/// The party records in the party after a load (flags `C0`): their addresses.
fn members(machine: &Machine) -> Vec<u32> {
    (0..PARTY_SLOTS)
        .map(|slot| PARTY + slot * RECORD)
        .filter(|&at| byte(machine, at) >= 0xC0)
        .collect()
}

/// Gohan's record in the loaded party.
fn gohan(machine: &Machine) -> u32 {
    members(machine)
        .into_iter()
        .find(|&at| byte(machine, at + 0x1C) == GOHAN)
        .expect("Gohan is in the loaded party")
}

/// The reference battle in `mode` from power-on to `frame`.
fn reference_to(rom: &[u8], mode: Mode, frame: u64) -> Machine {
    let mut machine = machine(rom, mode, None);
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

/// The defence factor and class the game leaves in Gohan's record after the Continue of the save with Gohan made `unit`.
fn after_the_load(rom: &[u8], mode: Mode, original: &[u8], unit: u8) -> (u8, u8) {
    let sram =
        save_with_gohan_as(original, unit).expect("the save's slot 1 has Gohan in the party");
    let machine = continued(rom, mode, sram);
    let at = gohan(&machine);
    assert_eq!(byte(&machine, at + 1), unit, "{mode:?}: the loaded Gohan is unit {unit:02X}");
    (byte(&machine, at + 0x17), byte(&machine, at + 0x1B))
}

/// The defence factor and class the game leaves in record 0 at the end of the reference battle, record 0 made `unit` before
/// it. At the map set-up's copy (from `06:E85C`) the record's `+17` and `+1B` are cleared, so what is there 30 frames later is
/// what the copy wrote.
fn after_the_battle(rom: &[u8], mode: Mode, unit: u8) -> (u8, u8) {
    let mut machine = reference_to(rom, mode, BEFORE_BATTLE);
    machine.write_wram(PARTY + 1, &[unit]).unwrap();
    assert!(run_to(&mut machine, COPY_ROW, 12_000), "{mode:?} unit {unit:02X}: the copy runs");
    assert_eq!(caller(&machine), COPY_ROW_RETURN, "from the map set-up (06:E85C)");
    machine.write_wram(PARTY + 0x17, &[0]).unwrap();
    machine.write_wram(PARTY + 0x1B, &[0]).unwrap();
    let at = machine.frame_count();
    while machine.frame_count() < at + 30 {
        let frame = machine.frame_count();
        machine.run_frame(battle_input(frame), &mut NullAudio).unwrap();
    }
    assert_eq!(byte(&machine, PARTY + 1), unit, "{mode:?}: record 0 is still unit {unit:02X}");
    (byte(&machine, PARTY + 0x17), byte(&machine, PARTY + 0x1B))
}

/// The reference battle in `mode` at the Saibaman's first hit on record 0 (unit `$09`), at the entry of the damage.
fn enemy_hit_on_record_0(rom: &[u8], mode: Mode) -> Machine {
    let mut machine = reference_to(rom, mode, BEFORE_BATTLE);
    machine.write_wram(PARTY + 1, &[NORMAL_GOHAN]).unwrap();
    while run_to(&mut machine, DAMAGE_ENTRY, BATTLE_FRAMES) {
        if byte(&machine, ACTIVE_SIDE) & 1 == 1 && byte(&machine, SIDE_A + 1) == NORMAL_GOHAN {
            return machine;
        }
    }
    panic!("the Saibaman never hits record 0");
}

/// The damage of the hit at `at` with side record A's unit `unit` and defence factor `factor`.
fn hit_with(at: &Machine, unit: u8, factor: u8) -> u32 {
    let mut machine = at.snapshot();
    machine.write_wram(SIDE_A + 1, &[unit]).unwrap();
    machine.write_wram(PARTY + 1, &[unit]).unwrap();
    machine.write_wram(SIDE_A + 0x17, &[factor]).unwrap();
    assert!(run_to(&mut machine, DAMAGE_STORED, BATTLE_FRAMES + 600), "the damage is stored");
    long(&machine, DAMAGE)
}

/// The fix's key is the load of byte 9 of the unit's row in the map set-up, and the store after it writes `+17`; the ROM's row
/// of `$3F` has a factor of 0 and the row of `$09` 30.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn the_fix_sits_on_the_load_of_the_units_defence_factor_in_the_map_set_up() {
    let rom = rom();
    let at = |address: u32, len: usize| {
        let offset = (address >> 16) as usize * 0x8000 + (address as usize & 0x7FFF);
        rom[offset..offset + len].to_vec()
    };
    assert_eq!(at(FIX_KEY, 4), [0xBF, 0x1D, 0xB2, 0x02], "LDA $02B21D,X");
    assert_eq!(at(FIX_KEY + 4, 3), [0x99, 0x17, 0x0B], "STA $0B17,Y");
    assert_eq!(row(&rom, SUPER_SAIYAN_2_GOHAN, 9), 0, "the ROM's factor of 3F");
    assert_eq!(row(&rom, NORMAL_GOHAN, 9), NORMAL_FACTOR, "the ROM's factor of 09");
    assert_eq!(row(&rom, SUPER_SAIYAN_2_GOHAN, 0), SUPER_SAIYAN_2_CLASS, "the ROM's class of 3F");
}

/// Enhanced: a save whose Gohan is `$3F` loads with the normal Gohan's factor and `$3F`'s own class. Classic: the original's
/// factor of 0 (a record of the limit the Classic mode keeps, not a behaviour wanted).
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn a_loaded_gohan_in_3f_takes_the_defence_of_the_normal_gohan() {
    let rom = rom();
    let original = save();
    let enhanced = after_the_load(&rom, Mode::Enhanced, &original, SUPER_SAIYAN_2_GOHAN);
    let classic = after_the_load(&rom, Mode::Classic, &original, SUPER_SAIYAN_2_GOHAN);
    println!("Gohan in 3F loaded: Enhanced (+17, +1B) {enhanced:02X?}, Classic {classic:02X?}");
    assert_eq!(enhanced, (NORMAL_FACTOR, SUPER_SAIYAN_2_CLASS), "Enhanced");
    assert_eq!(classic, (0x00, SUPER_SAIYAN_2_CLASS), "Classic keeps the original's factor");
}

/// The same at the end of a battle: record 0 made `$3F` in the reference battle.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn a_3f_record_takes_the_defence_of_the_normal_gohan_at_the_end_of_a_battle() {
    let rom = rom();
    let enhanced = after_the_battle(&rom, Mode::Enhanced, SUPER_SAIYAN_2_GOHAN);
    let classic = after_the_battle(&rom, Mode::Classic, SUPER_SAIYAN_2_GOHAN);
    println!(
        "record 0 in 3F after the battle: Enhanced (+17, +1B) {enhanced:02X?}, Classic {classic:02X?}"
    );
    assert_eq!(enhanced, (NORMAL_FACTOR, SUPER_SAIYAN_2_CLASS), "Enhanced");
    assert_eq!(classic, (0x00, SUPER_SAIYAN_2_CLASS), "Classic keeps the original's factor");
}

/// The Saibaman's first hit on record 0 (`forms_real_rom.rs`'s hit), with the factor the game itself left after a load and after
/// a battle: in Enhanced `$3F` takes the damage `$09` takes; in Classic `$3F`'s factor of 0 saturates the damage.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn the_same_enemy_hit_on_gohan_is_the_same_in_3f_as_in_09() {
    let rom = rom();
    let original = save();
    let mut checked = 0;
    for mode in [Mode::Enhanced, Mode::Classic] {
        let at = enemy_hit_on_record_0(&rom, mode);
        for path in ["load", "battle"] {
            let factor_of = |unit| match path {
                "load" => after_the_load(&rom, mode, &original, unit).0,
                _ => after_the_battle(&rom, mode, unit).0,
            };
            let normal = hit_with(&at, NORMAL_GOHAN, factor_of(NORMAL_GOHAN));
            let factor = factor_of(SUPER_SAIYAN_2_GOHAN);
            let damage = hit_with(&at, SUPER_SAIYAN_2_GOHAN, factor);
            println!(
                "{mode:?} after the {path}: 09 takes {normal}, 3F (factor {factor:#04X}) takes {damage}"
            );
            assert_eq!(normal, 6, "{mode:?} {path}: the reference hit on a factor of 30");
            match mode {
                Mode::Enhanced => assert_eq!(damage, normal, "{mode:?} {path}"),
                Mode::Classic => assert_eq!(damage, 0xFF_FFFF, "{mode:?} {path}: a divisor of 0"),
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 4, "two modes, two paths");
}

/// Every other unit loads, in Enhanced, with the factor and class of the Classic load: the fix acts on `$3F` only. Each unit is
/// put on the save's Gohan, whose record takes its ROM row's factor and class too; the other members of the loaded party are
/// checked as they are (one of `nail-porunga`'s, unit `$61`: as measured, its `+17` and `+1B` differ from the ROM's table
/// values; the cause was not looked into).
///
/// `0x4B` must stay in the list: it is the only one of the seven units whose factor is not `1E` (`32`), so it alone catches a
/// fix that writes `1E` for every unit.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn no_other_unit_is_changed_by_the_fix() {
    let rom = rom();
    let original = save();
    let mut checked = 0;
    for unit in [0x00_u8, 0x39, 0x3B, 0x09, 0x42, 0x50, 0x4B] {
        let sram = save_with_gohan_as(&original, unit).expect("the save's slot 1 has Gohan");
        let enhanced = continued(&rom, Mode::Enhanced, sram.clone());
        let classic = continued(&rom, Mode::Classic, sram);
        let records = members(&enhanced);
        assert_eq!(records, members(&classic), "unit {unit:02X}: the same party");
        let tested = gohan(&enhanced);
        for at in records {
            let member = byte(&enhanced, at + 1);
            let read = |machine: &Machine| (byte(machine, at + 0x17), byte(machine, at + 0x1B));
            println!(
                "Gohan made {unit:02X}: record {at:06X} unit {member:02X}: Enhanced {:02X?}, Classic {:02X?}",
                read(&enhanced),
                read(&classic)
            );
            assert_eq!(byte(&classic, at + 1), member);
            assert_eq!(read(&enhanced), read(&classic), "unit {member:02X}");
            if at == tested {
                assert_eq!(member, unit);
                assert_eq!(
                    read(&enhanced),
                    (row(&rom, unit, 9), row(&rom, unit, 0)),
                    "unit {unit:02X}"
                );
                if unit == 0x4B {
                    assert_eq!(read(&enhanced).0, 0x32, "4B keeps its factor of 50");
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 7, "each unit was loaded on Gohan");
}
