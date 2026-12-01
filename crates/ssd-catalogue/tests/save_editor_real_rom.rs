//! The save editor against the real game: a slot edited by `ssd_menus::saveedit` is loaded by the game's own Continue, the game's
//! own level-up routine runs on the edited member, and the bag comes back with its counts. With the example pack `free-progression`
//! (a level cap of 999) a member edited to level 150 loads with its wide level, EXP and BP. Goku and Vegeta edited to another form
//! load with the new unit, and every form of the editor's list fights the reference battle back to the map.
//!
//! Needs the game's ROM and a save to edit (a copy: the test never writes it):
//! `SSD_ROM_PATH=... SSD_SAVE_PATH=... cargo test -p ssd-catalogue --release --test save_editor_real_rom -- --ignored --nocapture`.

use ssd_catalogue::{Catalogue, game};
use ssd_game::data as d;
use ssd_game::menu::driver::Driver;
use ssd_game::scripts::battle_input;
use ssd_menus::bag::{Rules, Sidecar};
use ssd_menus::cheats::CheatSidecar;
use ssd_menus::mods_state::ModsSidecar;
use ssd_menus::options::SlotOptions;
use ssd_menus::saveedit::{
    CLASS_AT, DEFENCE_AT, Editor, Key, Page, Row, Sidecars, forms_of, scene, story,
};
use ssd_oracle::{
    DEFAULT_WRAM_SEED, HookTable, HostEvent, Joypad, Machine, MemorySaveStore, NullAudio,
    StatusRegister, Stopped, Stops,
};
use ssd_save::{Item, Record, SaveFile, Slot, SlotStatus};

const WRAM: u32 = 0x7E_0000;
/// The slot's zeni in work RAM, a word (`re/symbols.toml`: `zeni`).
const ZENI_WRAM: u32 = 0x7E_01B4;
const PARTY: u32 = 0x7E_0B00;
const RECORD: usize = 0x20;
const GOHAN: u8 = 1;
const CALL: u32 = 0x7F_FE00;

fn rom() -> Vec<u8> {
    let path = std::env::var("SSD_ROM_PATH").expect("SSD_ROM_PATH");
    let bytes = std::fs::read(path).unwrap();
    let rom = ssd_rom::normalize(&bytes, None).unwrap();
    assert_eq!(ssd_rom::crc32(&rom.bytes), ssd_rom::CANONICAL_CRC32, "not the canonical ROM");
    rom.bytes
}

/// The picker's cursor goes to `object`.
fn go_to(editor: &mut Editor, object: u8) {
    for _ in 0..40 {
        if editor.session().unwrap().pick == usize::from(object) {
            return;
        }
        editor.key(Key::R);
    }
    panic!("object {object} is not in the picker");
}

fn byte(machine: &Machine, address: u32) -> u8 {
    machine.wram()[(address - WRAM) as usize]
}

fn word(machine: &Machine, address: u32) -> u16 {
    u16::from_le_bytes([byte(machine, address), byte(machine, address + 1)])
}

/// The game's Continue of slot 1: the title, Continue, the slot and Yes (the timeline of `xtask replay-from-save`).
const CONTINUE: &str =
    "1700 -\n4 start\n60 -\n4 right\n20 -\n4 start\n100 -\n4 a\n200 -\n8 a\n400 -\n";

fn continue_machine(rom: &[u8], sram: &[u8]) -> Machine {
    let mut saves = MemorySaveStore::default();
    saves.0.insert("sav".to_owned(), sram.to_vec());
    let mut machine = Machine::new(rom.to_vec(), Box::new(saves)).unwrap();
    for pad in ssd_game::scripts::parse_timeline(CONTINUE).unwrap() {
        machine.run_frame(pad, &mut NullAudio).unwrap();
    }
    machine
}

/// The party record of `character` in work RAM: its offset.
fn record_of(machine: &Machine, character: u8) -> Option<u32> {
    (0..9_u32)
        .map(|slot| PARTY + slot * RECORD as u32)
        .find(|&at| byte(machine, at) >= 0xC0 && byte(machine, at + 0x1C) == character)
}

fn bp_of(machine: &Machine, at: u32) -> u32 {
    u32::from(word(machine, at + 7)) | u32::from(byte(machine, at + 9)) << 16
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

/// `levels` more levels through the story's own routine (`03:C64A`: `$164C` the character, `$164D` the levels less one).
fn raise(machine: &mut Machine, character: u8, levels: u8) {
    machine.write_wram(0x7E_164C, &[character]).unwrap();
    machine.write_wram(0x7E_164D, &[levels - 1]).unwrap();
    call(machine, 0x03_C64A);
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn an_edited_slot_loads_keeps_its_bag_and_its_bp_delta_on_every_level_up_of_the_game() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let gohan = &catalogue.characters[usize::from(GOHAN)];
    let table = |level: u8| game::stats_at(gohan, level).unwrap().bp;
    // Two ordinary objects (no story check): the editor adds them without a question.
    let ordinary: Vec<u8> = (0..40_u8).filter(|&o| !story(&labels, o)).collect();
    let (first, second) = (ordinary[1], ordinary[2]);

    // The slot: the save's slot 1 with Gohan in the party at level 20 with the game's own BP, and a short bag.
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    let mut file = SaveFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut slot = file.slot(0).unwrap();
    let mut record = game::new_record(gohan, 20, 3).unwrap();
    assert_eq!(record.bp(), table(20));
    record.set_flags(0xC0);
    slot.set_record(GOHAN, &record).unwrap();
    let mut party = slot.party();
    if !party.contains(&GOHAN) {
        party.push(GOHAN);
    }
    slot.set_party(&party).unwrap();
    let attr = labels.objects[usize::from(first)].attribute & !1;
    slot.set_item_list(&[(Item { id: first, attr }, 0), (Item { id: first, attr }, 0)]).unwrap();
    file.set_slot(0, &slot).unwrap();
    let before = file.as_bytes().to_vec();

    // The editor: Gohan to level 30 (the table's BP), +3000 BP, two Dragon Balls' worth of bag work.
    let mut editor = Editor::open(&before, &labels, &Sidecar::empty(), [false; 3]).unwrap();
    editor.key(Key::A);
    while editor.session().unwrap().members[editor.session().unwrap().member].id != GOHAN {
        editor.key(Key::R);
    }
    for _ in 0..10 {
        editor.key(Key::Right);
    }
    assert_eq!(
        editor.session().unwrap().members[editor.session().unwrap().member].record.bp(),
        table(30)
    );
    editor.key(Key::Down);
    for _ in 0..3000 {
        editor.key(Key::Right);
    }
    // The bag: the All page, the picker, three more of object 2 and one of object 4; one Turtle-like stack removed later.
    while editor.session().unwrap().page != Page::All {
        editor.key(Key::R);
    }
    editor.key(Key::X);
    go_to(&mut editor, first);
    editor.key(Key::Right);
    editor.key(Key::Right);
    editor.key(Key::A); // 3 more of the first object
    editor.key(Key::Y);
    go_to(&mut editor, second);
    editor.key(Key::A); // one of the second
    editor.key(Key::B);
    editor.key(Key::Start);
    editor.key(Key::Up);
    editor.key(Key::Up);
    editor.key(Key::A);
    let commit = editor.take_commit().expect("a write");
    let edited = SaveFile::from_bytes(&commit.sram).unwrap();
    let edited_slot: Slot = edited.slot(0).unwrap();
    assert_eq!(edited_slot.record(GOHAN).unwrap().level(), 30);
    assert_eq!(edited_slot.record(GOHAN).unwrap().bp(), table(30) + 3000);
    // Other slots are untouched.
    assert_eq!(commit.sram[0x600..0x1000], before[0x600..0x1000]);

    // The sidecars, re-keyed as the app does.
    let (mut bags, mut cheats, mut mods, mut options) =
        (Sidecar::empty(), CheatSidecar::empty(), ModsSidecar::empty(), SlotOptions::empty());
    commit.rekey(&mut Sidecars {
        bags: &mut bags,
        cheats: &mut cheats,
        mods: &mut mods,
        options: &mut options,
    });
    assert!(cheats.marked(0, commit.new_checksum), "the CHEATS badge");

    // The game's own Continue loads the edited slot.
    let mut machine = continue_machine(&rom, &commit.sram);
    let at = record_of(&machine, GOHAN).expect("Gohan is in the loaded party");
    assert_eq!(
        (byte(&machine, at + 2), bp_of(&machine, at)),
        (30, table(30) + 3000),
        "loaded as edited"
    );
    assert_eq!(word(&machine, at + 10), edited_slot.record(GOHAN).unwrap().max_hp());
    let count = usize::from(byte(&machine, d::ITEM_COUNT));
    let listed: Vec<u8> = (0..count).map(|i| byte(&machine, d::ITEM_LIST + 2 * i as u32)).collect();
    let saved: Vec<u8> = edited_slot.items().iter().map(|item| item.id).collect();
    assert_eq!(listed, saved, "the game's item list is what the editor wrote");

    // The bag survives Continue with its counts: the driver binds to the sidecar's bag, not to a rebuild from the list.
    let mut driver = Driver::with_bag(labels.clone(), Rules::default(), bags.clone());
    for _ in 0..30 {
        let frame = driver.frame(machine.wram(), machine.sram(), Joypad::default());
        for event in &frame.events {
            if let HostEvent::Wram { address, bytes } = event {
                machine.write_wram(*address, bytes).unwrap();
            }
        }
        machine.run_frame(frame.pad, &mut NullAudio).unwrap();
    }
    let bag = driver.bag().expect("the bag is bound");
    assert_eq!(bag.units_of(first), commit.bag.units_of(first));
    assert_eq!(bag.units_of(first), 5, "2 + 3 units of the first object");
    assert_eq!(bag.units_of(second), 1);
    assert_eq!(bag, &commit.bag, "the sidecar's bag, not a rebuild");
    assert_eq!(usize::from(byte(&machine, d::ITEM_COUNT)), count, "the list was not rewritten");

    // The game's own level-up: five more levels add the five rows, so the +3000 stays.
    raise(&mut machine, GOHAN, 5);
    let at = record_of(&machine, GOHAN).unwrap();
    assert_eq!(byte(&machine, at + 2), 35);
    assert_eq!(
        bp_of(&machine, at),
        table(35) + 3000,
        "the delta over the game's table is kept by the level-up"
    );
    println!("level 35: BP {} = table {} + 3000", bp_of(&machine, at), table(35));
    // And the cap: the level-up stops at the character's cap.
    raise(&mut machine, GOHAN, 30);
    let at = record_of(&machine, GOHAN).unwrap();
    assert_eq!(byte(&machine, at + 2), gohan.level_cap);
    assert_eq!(bp_of(&machine, at), table(gohan.level_cap) + 3000);

    // A negative delta is kept the same way.
    let mut low = Editor::open(&before, &labels, &Sidecar::empty(), [false; 3]).unwrap();
    low.key(Key::A);
    while low.session().unwrap().members[low.session().unwrap().member].id != GOHAN {
        low.key(Key::R);
    }
    low.key(Key::Down);
    for _ in 0..1000 {
        low.key(Key::Left);
    }
    low.key(Key::Start);
    low.key(Key::Up);
    low.key(Key::Up);
    low.key(Key::A);
    let commit = low.take_commit().expect("a write");
    let mut machine = continue_machine(&rom, &commit.sram);
    assert_eq!(bp_of(&machine, record_of(&machine, GOHAN).unwrap()), table(20) - 1000);
    raise(&mut machine, GOHAN, 4);
    let at = record_of(&machine, GOHAN).unwrap();
    assert_eq!((byte(&machine, at + 2), bp_of(&machine, at)), (24, table(24) - 1000));
}

/// The machine of the example pack `examples/free-progression` (its `level_cap` is 999), with the game's hooks.
fn pack_machine(rom: &[u8], sram: Option<&[u8]>) -> Machine {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/free-progression");
    let packs = [ssd_mod::Pack::open(&dir).unwrap()];
    ssd_mod::check_set(rom, &packs, ssd_mod::CheckOptions { allow_rom_bytes: false }).unwrap();
    let image = ssd_mod::build(rom, &packs).unwrap().bytes;
    let mut saves = MemorySaveStore::default();
    if let Some(sram) = sram {
        saves.0.insert("sav".to_owned(), sram.to_vec());
    }
    let mut machine =
        Machine::with_image(image, ssd_rom::crc32(rom), Box::new(saves), DEFAULT_WRAM_SEED)
            .unwrap();
    let mut table = HookTable::new();
    ssd_game::mods::install(&mut table);
    machine.set_hook_table(Some(table));
    machine
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn with_the_pack_a_slot_edited_to_level_150_loads_with_its_wide_level_exp_and_bp() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let gohan = &catalogue.characters[usize::from(GOHAN)];

    // The slot: a copy of the save's slot 1 with Gohan in the party at level 20 with the game's own BP.
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    let mut file = SaveFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut slot = file.slot(0).unwrap();
    let mut record = game::new_record(gohan, 20, 3).unwrap();
    record.set_flags(0xC0);
    slot.set_record(GOHAN, &record).unwrap();
    let mut party = slot.party();
    if !party.contains(&GOHAN) {
        party.push(GOHAN);
    }
    slot.set_party(&party).unwrap();
    file.set_slot(0, &slot).unwrap();
    let before = file.as_bytes().to_vec();

    // The editor's BP limit holds the curve of every character at the top level.
    for (id, growth) in labels.growth.iter().enumerate().take(8) {
        let top = growth.anchor().unwrap().at(999).bp;
        println!("character {id}: BP at level 999 {top}");
        assert!(top <= ssd_menus::saveedit::BP_MAX_WIDE, "character {id}");
    }

    // The level cap is the one the game reads from the pack's image.
    let probe = pack_machine(&rom, None);
    let cap = ssd_game::mods::level_cap_in(|address| probe.peek(address).unwrap_or(0));
    assert_eq!(cap, Some(999));
    let plain = Machine::new(rom.clone(), Box::new(MemorySaveStore::default())).unwrap();
    assert_eq!(ssd_game::mods::level_cap_in(|address| plain.peek(address).unwrap_or(0)), None);

    // The editor: Gohan to level 150 (one press a level), then a big BP delta with a held key.
    let mut editor = Editor::open(&before, &labels, &Sidecar::empty(), [false; 3]).unwrap();
    editor.set_progression(cap, &ModsSidecar::empty());
    editor.key(Key::A);
    while editor.session().unwrap().members[editor.session().unwrap().member].id != GOHAN {
        editor.key(Key::R);
    }
    let level = |editor: &Editor| {
        editor.session().unwrap().members[editor.session().unwrap().member].level()
    };
    while level(&editor) < 150 {
        editor.key(Key::Right);
    }
    let table = labels.growth[usize::from(GOHAN)].anchor().unwrap().at(150);
    let member = editor.session().unwrap().members[editor.session().unwrap().member].clone();
    assert_eq!((member.level(), member.record.level(), member.bp()), (150, 99, table.bp));
    editor.key(Key::Down);
    let bp =
        |editor: &Editor| editor.session().unwrap().members[editor.session().unwrap().member].bp();
    for _ in 0..200_000 {
        if bp(&editor) > table.bp + 20_000_000 {
            break;
        }
        editor.held(1);
    }
    let edited = editor.session().unwrap().members[editor.session().unwrap().member].clone();
    assert!(edited.bp() > table.bp + 20_000_000 && edited.bp() > 1 << 24, "{}", edited.bp());
    editor.key(Key::Start);
    editor.key(Key::Up);
    editor.key(Key::Up);
    editor.key(Key::A);
    let commit = editor.take_commit().expect("a write");

    // The record in the save holds the byte and the low 24 bits; the mod state holds the rest.
    let written =
        SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap().record(GOHAN).unwrap();
    assert_eq!((written.level(), u64::from(written.bp())), (99, edited.bp() & 0xFF_FFFF));
    let (mut bags, mut cheats, mut mods, mut options) =
        (Sidecar::empty(), CheatSidecar::empty(), ModsSidecar::empty(), SlotOptions::empty());
    commit.rekey(&mut Sidecars {
        bags: &mut bags,
        cheats: &mut cheats,
        mods: &mut mods,
        options: &mut options,
    });
    assert!(mods.entry_for(0, commit.new_checksum).is_some_and(|state| state.levels.is_some()));
    // `SSD_DUMP_DIR`: the edited save and its sidecar files go there, for a UI snapshot of the app on them.
    if let Ok(dir) = std::env::var("SSD_DUMP_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ssd.sav"), &commit.sram).unwrap();
        std::fs::write(dir.join("ssd.mods"), mods.to_bytes()).unwrap();
        std::fs::write(dir.join("ssd.bag"), bags.to_bytes()).unwrap();
        std::fs::write(dir.join("ssd.cheats"), cheats.to_bytes()).unwrap();
    }

    // The game's own Continue loads it, and the driver puts the mod state in work RAM as the app does.
    let mut machine = pack_machine(&rom, Some(&commit.sram));
    for pad in ssd_game::scripts::parse_timeline(CONTINUE).unwrap() {
        machine.run_frame(pad, &mut NullAudio).unwrap();
    }
    let mut driver = Driver::with_bag(labels.clone(), Rules::default(), bags).with_mods(mods);
    for _ in 0..30 {
        let frame = driver.frame(machine.wram(), machine.sram(), Joypad::default());
        for event in &frame.events {
            if let HostEvent::Wram { address, bytes } = event {
                machine.write_wram(*address, bytes).unwrap();
            }
        }
        machine.run_frame(frame.pad, &mut NullAudio).unwrap();
    }
    let at = record_of(&machine, GOHAN).expect("Gohan is in the loaded party");
    let slot_index = (at - PARTY) / RECORD as u32;
    let wide_level = word(&machine, ssd_game::mods::state::wide_level_at(GOHAN));
    let exp_high = byte(&machine, ssd_game::mods::state::exp_high_at(GOHAN));
    let bp_high = word(&machine, ssd_game::mods::state::BLOCK + 2 * slot_index);
    let loaded_bp = u64::from(bp_high) << 24 | u64::from(bp_of(&machine, at));
    let exp = u64::from(exp_high) << 24
        | u64::from(word(&machine, at + 0x0F))
        | u64::from(byte(&machine, at + 0x11)) << 16;
    println!("loaded: byte {} wide {wide_level} BP {loaded_bp} EXP {exp}", byte(&machine, at + 2));
    assert_eq!(byte(&machine, at + 2), 99, "the record's byte saturates at 99");
    assert_eq!(wide_level, 150, "the wide level");
    assert_eq!(loaded_bp, edited.bp(), "the wide BP");
    assert_eq!(exp, table.exp, "the EXP the level begins at");
    assert_eq!(word(&machine, at + 10), table.max_hp);

    // The HD Status screen reads the same.
    let view = ssd_game::menu::MenuProbe::new(machine.wram(), &labels).status_view(0);
    let shown = view.members.iter().find(|m| m.name == labels.characters[usize::from(GOHAN)].name);
    let shown = shown.expect("Gohan on the Status screen");
    assert_eq!((shown.level, shown.bp, shown.exp), (150, edited.bp(), table.exp));

    // The game's own level-up goes on from the edited member: the next level's row is the curve's, the delta is kept.
    raise(&mut machine, GOHAN, 1);
    let at = record_of(&machine, GOHAN).unwrap();
    let anchor = labels.growth[usize::from(GOHAN)].anchor().unwrap();
    let bp_high = word(&machine, ssd_game::mods::state::BLOCK + 2 * slot_index);
    let bp_now = u64::from(bp_high) << 24 | u64::from(bp_of(&machine, at));
    assert_eq!(word(&machine, ssd_game::mods::state::wide_level_at(GOHAN)), 151);
    assert_eq!(
        bp_now,
        edited.bp() + anchor.bp_gain(151),
        "BP = curve(level) + delta, after a level-up"
    );
}

/// An editor on `sram` with slot `slot` open and the party page on member `id`.
fn editor_on(sram: &[u8], labels: &ssd_menus::view::Labels, slot: usize, id: u8) -> Editor {
    let mut editor = Editor::open(sram, labels, &Sidecar::empty(), [false; 3]).unwrap();
    for _ in 0..slot {
        editor.key(Key::Down);
    }
    editor.key(Key::A);
    for _ in 0..9 {
        if member(&editor).id == id {
            return editor;
        }
        editor.key(Key::R);
    }
    panic!("member {id} is not in slot {slot}'s party");
}

fn member(editor: &Editor) -> &ssd_menus::saveedit::Member {
    let session = editor.session().unwrap();
    &session.members[session.member]
}

/// Start, then Write: the commit.
fn write(editor: &mut Editor) -> ssd_menus::saveedit::Commit {
    editor.key(Key::Start);
    editor.key(Key::Up);
    editor.key(Key::Up);
    editor.key(Key::A);
    editor.take_commit().expect("a write")
}

/// The offsets at which two records differ.
fn differing(a: &Record, b: &Record) -> Vec<usize> {
    (0..a.0.len()).filter(|&i| a.0[i] != b.0[i]).collect()
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn an_edited_ki_bonus_and_zeni_load_and_the_bonus_survives_the_games_level_ups() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let gohan = &catalogue.characters[usize::from(GOHAN)];
    let table_ki = |level: u8| game::stats_at(gohan, level).unwrap().max_ki;
    // The table's max KI of character `id` at `level` (none for a character without a level table).
    let table_of = |id: u8, level: u8| {
        let character = catalogue.characters.iter().find(|c| c.id == id)?;
        game::stats_at(character, level).ok().map(|stats| stats.max_ki)
    };
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    let original = std::fs::read(path).unwrap();
    let file = SaveFile::from_bytes(&original).unwrap();
    let good: Vec<usize> = (0..ssd_save::SLOT_COUNT)
        .filter(|&index| {
            let status = file.status(index).unwrap();
            println!("slot {index}: {status:?}");
            matches!(status, SlotStatus::Good | SlotStatus::FromBackup)
        })
        .collect();

    // The save as it is. Every member's record names the character the party list names: the editor picks the level table
    // by the list's id, the game by the record's `+1C`. And every member's KI against its table (the evidence for "a save's
    // own max KI is the table's": a delta that is not 0 goes into the report).
    let mut not_full = None;
    let mut listed = 0;
    for &index in &good {
        let slot = file.slot(index).unwrap();
        for id in slot.party() {
            listed += 1;
            let record = slot.record(id).unwrap();
            assert_eq!(
                record.character_id(),
                id,
                "slot {index}: the party list's id and the record's"
            );
            let table = table_of(id, record.level());
            let delta = table.map(|table| i32::from(record.max_ki()) - i32::from(table));
            println!(
                "slot {index} member {id} LV {}: KI {} / max KI {} / table {table:?} / delta {delta:?}",
                record.level(),
                record.ki(),
                record.max_ki()
            );
            if not_full.is_none() && record.ki() < record.max_ki() {
                not_full = Some((index, id));
            }
        }
    }
    assert!(listed > 0, "no member in the save's good slots");

    // A member whose KI is not full: Right then Left on the KI row is no change, and the save is written as it was. When the
    // save has none (its members' KI is full), a copy of it with a member's KI at half its max KI.
    let (source, (index, id)) = match not_full {
        Some(found) => (original.clone(), found),
        None => {
            let index = good[0];
            let mut made = SaveFile::from_bytes(&original).unwrap();
            let mut slot = made.slot(index).unwrap();
            let id = slot
                .party()
                .into_iter()
                .find(|&id| (2..999).contains(&slot.record(id).unwrap().max_ki()))
                .expect("a member with a max KI below 999");
            let mut record = slot.record(id).unwrap();
            record.set_ki(record.max_ki() / 2);
            slot.set_record(id, &record).unwrap();
            made.set_slot(index, &slot).unwrap();
            println!(
                "no member whose KI is not full in this save: made slot {index} member {id} KI {} of {}",
                record.ki(),
                record.max_ki()
            );
            (made.as_bytes().to_vec(), (index, id))
        }
    };
    {
        let mut editor = editor_on(&source, &labels, index, id);
        let opened = member(&editor).record;
        editor.key(Key::Down);
        editor.key(Key::Down);
        assert_eq!(editor.session().unwrap().row, Row::Ki);
        editor.key(Key::Right);
        let raised = member(&editor).record;
        assert_eq!((raised.max_ki(), raised.ki()), (opened.max_ki() + 1, opened.max_ki() + 1));
        editor.key(Key::Left);
        assert_eq!(member(&editor).record, opened, "the opened KI is back");
        assert!(!editor.changed());
        editor.key(Key::Start);
        assert!(editor.take_commit().is_none(), "nothing to write");
        assert_eq!(editor.notice(), Some("Nothing changed."));
        // The same with a write the zeni row forces: the save is the one the same change of the zeni alone writes (a write
        // also puts the item list back from the bag, the KI aside).
        let zeni_write = |round_trip: bool| {
            let mut editor = editor_on(&source, &labels, index, id);
            editor.key(Key::Down);
            editor.key(Key::Down);
            if round_trip {
                editor.key(Key::Right);
                editor.key(Key::Left);
            }
            editor.key(Key::Down);
            let zeni = editor.session().unwrap().zeni;
            editor.key(if zeni < ssd_save::ZENI_MAX { Key::Right } else { Key::Left });
            write(&mut editor).sram
        };
        let (with, without) = (zeni_write(true), zeni_write(false));
        let written = SaveFile::from_bytes(&with).unwrap().slot(index).unwrap();
        assert_eq!(written.record(id).unwrap(), opened, "the member's record is the save's");
        assert!(with == without, "the KI's Right and Left changed no byte of the write");
        let base = ssd_save::SLOT_BASES[index];
        let moved: Vec<usize> = (base..base + ssd_save::SLOT_LEN)
            .filter(|&i| without[i] != source[i])
            .map(|i| i - base)
            .collect();
        println!(
            "slot {index} member {id} (KI {} of {}): Right, Left wrote nothing; with the zeni changed too the write is the \
             zeni's alone, whose bytes off the save are at {moved:x?}",
            opened.ki(),
            opened.max_ki()
        );
    }

    // A change of the level alone: v1.1 keeps the max KI's delta over the table; v1.0.1 set the max KI and the KI to the
    // table's value. The bytes the two would write differently, member by member.
    let mut checked = 0;
    for &index in &good {
        for id in file.slot(index).unwrap().party() {
            let opened = file.slot(index).unwrap().record(id).unwrap();
            let Some(table) = table_of(id, opened.level()) else { continue };
            checked += 1;
            let cap = catalogue.characters.iter().find(|c| c.id == id).unwrap().level_cap;
            let mut editor = editor_on(&original, &labels, index, id);
            editor.key(if opened.level() < cap { Key::Right } else { Key::Left });
            let commit = write(&mut editor);
            let written = SaveFile::from_bytes(&commit.sram)
                .unwrap()
                .slot(index)
                .unwrap()
                .record(id)
                .unwrap();
            let row = table_of(id, written.level()).unwrap();
            let delta = i32::from(opened.max_ki()) - i32::from(table);
            let kept = (i32::from(row) + delta).clamp(0, i32::from(row.max(999)));
            assert_eq!(
                (i32::from(written.max_ki()), i32::from(written.ki())),
                (kept, kept),
                "slot {index} member {id}: the table's max KI plus the delta"
            );
            let mut old = written;
            old.set_max_ki(row);
            old.set_ki(row);
            println!(
                "slot {index} member {id} LV {} > {}: KI {}/{} > v1.1 {}/{}, v1.0.1 {}/{}; bytes changed {:?}; v1.0.1 differs at {:?}",
                opened.level(),
                written.level(),
                opened.ki(),
                opened.max_ki(),
                written.ki(),
                written.max_ki(),
                old.ki(),
                old.max_ki(),
                differing(&opened, &written),
                differing(&written, &old)
            );
        }
    }
    assert!(checked > 0, "no member with a level table in the save's good slots");

    // Slot 0 with Gohan at level 20 (game::new_record, the table's KI), as the BP test builds it.
    let mut file = SaveFile::from_bytes(&original).unwrap();
    let mut slot = file.slot(0).unwrap();
    let mut record = game::new_record(gohan, 20, 3).unwrap();
    assert_eq!((record.max_ki(), record.ki()), (table_ki(20), table_ki(20)));
    record.set_flags(0xC0);
    slot.set_record(GOHAN, &record).unwrap();
    let mut party = slot.party();
    if !party.contains(&GOHAN) {
        party.push(GOHAN);
    }
    slot.set_party(&party).unwrap();
    file.set_slot(0, &slot).unwrap();
    let before = file.as_bytes().to_vec();
    let bonus = if table_ki(30) + 50 > 999 { 10 } else { 50 };

    // The editor: Gohan's KI row up by the bonus, one press a point; then the level row from 20 to 25, which keeps the bonus
    // over the new level's table and fills the KI; the zeni row to 999; Write.
    let mut editor = editor_on(&before, &labels, 0, GOHAN);
    editor.key(Key::Down);
    editor.key(Key::Down);
    assert_eq!(editor.session().unwrap().row, Row::Ki);
    for _ in 0..bonus {
        editor.key(Key::Right);
    }
    let edited = member(&editor).record;
    assert_eq!((edited.max_ki(), edited.ki()), (table_ki(20) + bonus, table_ki(20) + bonus));
    editor.key(Key::Up);
    editor.key(Key::Up);
    assert_eq!(editor.session().unwrap().row, Row::Level);
    for _ in 0..5 {
        editor.key(Key::Right);
    }
    let edited = member(&editor).record;
    assert_eq!(edited.level(), 25);
    assert_eq!(
        (edited.max_ki(), edited.ki()),
        (table_ki(25) + bonus, table_ki(25) + bonus),
        "a level change keeps the KI bonus and fills the KI"
    );
    for _ in 0..3 {
        editor.key(Key::Down);
    }
    assert_eq!(editor.session().unwrap().row, Row::Zeni);
    let opened_zeni = editor.session().unwrap().zeni;
    assert_ne!(opened_zeni, 999, "the save's zeni is already 999");
    for _ in 0..1000 {
        if editor.session().unwrap().zeni == 999 {
            break;
        }
        editor.key(Key::Right);
    }
    assert_eq!(editor.session().unwrap().zeni, 999);
    let commit = write(&mut editor);
    let edited_slot = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    let written = edited_slot.record(GOHAN).unwrap();
    assert_eq!(written.level(), 25);
    assert_eq!((written.max_ki(), written.ki()), (table_ki(25) + bonus, table_ki(25) + bonus));
    assert_eq!(edited_slot.zeni(), 999);
    assert_eq!(commit.sram[0x600..0x1000], before[0x600..0x1000], "other slots are untouched");
    let (mut bags, mut cheats, mut mods, mut options) =
        (Sidecar::empty(), CheatSidecar::empty(), ModsSidecar::empty(), SlotOptions::empty());
    commit.rekey(&mut Sidecars {
        bags: &mut bags,
        cheats: &mut cheats,
        mods: &mut mods,
        options: &mut options,
    });
    assert!(cheats.marked(0, commit.new_checksum), "the CHEATS badge");

    // The game's own Continue loads them.
    let mut machine = continue_machine(&rom, &commit.sram);
    let at = record_of(&machine, GOHAN).expect("Gohan is in the loaded party");
    assert_eq!(byte(&machine, at + 2), 25);
    assert_eq!(
        (word(&machine, at + 12), word(&machine, at + 5)),
        (table_ki(25) + bonus, table_ki(25) + bonus),
        "max KI and KI loaded as edited"
    );
    assert_eq!(word(&machine, ZENI_WRAM), 999, "the zeni loaded as edited");
    println!(
        "zeni {opened_zeni} > 999; Gohan LV 20 > 25 in the editor: max KI {} = table {} + {bonus}",
        word(&machine, at + 12),
        table_ki(25)
    );

    // The game's own level-up: five more levels add the five rows' KI, so the bonus stays.
    raise(&mut machine, GOHAN, 5);
    let at = record_of(&machine, GOHAN).unwrap();
    assert_eq!(byte(&machine, at + 2), 30);
    println!(
        "level 30: max KI {} KI {} (table {} + {bonus})",
        word(&machine, at + 12),
        word(&machine, at + 5),
        table_ki(30)
    );
    assert_eq!(
        word(&machine, at + 12),
        table_ki(30) + bonus,
        "the KI bonus over the game's table is kept by the level-up"
    );

    // A max KI of 999 (the editor's cap; set in the loaded record) and one more level of the game's own: the level-up does
    // not stop at 999, it adds the table's step, so a max KI of four digits comes from the game itself.
    machine.write_wram(at + 12, &999_u16.to_le_bytes()).unwrap();
    machine.write_wram(at + 5, &999_u16.to_le_bytes()).unwrap();
    raise(&mut machine, GOHAN, 1);
    let at = record_of(&machine, GOHAN).unwrap();
    assert_eq!(byte(&machine, at + 2), 31);
    let step = table_ki(31) - table_ki(30);
    println!(
        "level 31 from max KI 999: max KI {} KI {} (table {} > {}, a step of {step})",
        word(&machine, at + 12),
        word(&machine, at + 5),
        table_ki(30),
        table_ki(31)
    );
    assert_eq!(
        word(&machine, at + 12),
        999 + step,
        "the game's level-up adds the table's step past 999"
    );
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn a_member_outside_the_party_is_listed_edited_and_loads_in_the_roster() {
    const KRILLIN: u8 = 3;
    /// The roster image of the loaded game: twelve records from `$7E:2800`.
    const ROSTER: u32 = 0x7E_2800;
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let krillin = &catalogue.characters[usize::from(KRILLIN)];

    // The slot: a copy of the save's slot 1 with Krillin joined at level 20 and waiting outside the party (flags cleared).
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    let mut file = SaveFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut slot = file.slot(0).unwrap();
    let mut record = game::new_record(krillin, 20, 4).unwrap();
    record.set_flags(0);
    slot.set_record(KRILLIN, &record).unwrap();
    let party = slot.party();
    assert!(!party.contains(&KRILLIN));
    file.set_slot(0, &slot).unwrap();
    let before = file.as_bytes().to_vec();

    // The editor lists the party, then him, and no character who never joined (the roster's other records are the memory's).
    let mut editor = Editor::open(&before, &labels, &Sidecar::empty(), [false; 3]).unwrap();
    editor.key(Key::A);
    let listed: Vec<(u8, bool)> =
        editor.session().unwrap().members.iter().map(|m| (m.id, m.in_party())).collect();
    println!("members listed: {listed:?}");
    assert_eq!(
        listed.iter().filter(|(_, in_party)| *in_party).map(|(id, _)| *id).collect::<Vec<_>>(),
        party
    );
    assert_eq!(listed.last(), Some(&(KRILLIN, false)), "Krillin is listed after the party");
    assert_eq!(
        listed.iter().filter(|(_, in_party)| !in_party).count(),
        1,
        "the other records of the roster are not characters who joined"
    );

    // Krillin to level 30, with a BP delta: the record is written, the party and the other records are not touched.
    while editor.session().unwrap().members[editor.session().unwrap().member].id != KRILLIN {
        editor.key(Key::R);
    }
    for _ in 0..10 {
        editor.key(Key::Right);
    }
    let edited = editor.session().unwrap().members[editor.session().unwrap().member].clone();
    assert_eq!((edited.id, edited.level()), (KRILLIN, 30));
    editor.key(Key::Start);
    editor.key(Key::Up);
    editor.key(Key::Up);
    editor.key(Key::A);
    let commit = editor.take_commit().expect("a write");
    assert_eq!(commit.edited, [(None, KRILLIN)]);
    let written = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    assert_eq!(written.record(KRILLIN).unwrap(), edited.record);
    assert_eq!(written.party(), party, "the party is as it was");

    // The game's own Continue loads it: the roster image has Krillin as edited, and he is not in the party.
    let machine = continue_machine(&rom, &commit.sram);
    assert_eq!(record_of(&machine, KRILLIN), None, "he is not in the loaded party");
    let at = ROSTER + 0x20 * u32::from(KRILLIN);
    assert_eq!(byte(&machine, at + 2), 30, "the level in the roster");
    assert_eq!(bp_of(&machine, at), edited.record.bp(), "the BP in the roster");
    assert_eq!(word(&machine, at + 10), edited.record.max_hp());
}

// ---- Forms ----

/// The characters the form table may list, with the unit name pointer (bank 02) of their own unit: Goku, Gohan, Vegeta.
const FORM_CHARACTERS: [(u8, u16); 3] = [(0, 0xABBE), (1, 0xABC3), (7, 0xABEE)];
/// The forms the load test writes: Goku to Super Saiyan (3B), Vegeta to Super Saiyan (4B). One whom the save has in that form
/// already takes the first form of his list that is not it (Goku in 3B, as the saves of the last fight have him, goes to 00).
const FORM_EDITS: [(u8, u8); 2] = [(0, 0x3B), (7, 0x4B)];
/// The record's bytes the game's map set-up rewrites on a load (`06:E8EE`): `+0E` from the level table, `+17` and `+1B` from
/// the unit row.
const REWRITTEN_ON_LOAD: [usize; 3] = [0x0E, DEFENCE_AT, CLASS_AT];
/// `06:E8EE`: copies `unit_stats` bytes 9 and 0 into `+17` and `+1B` of every party record in use (`forms_real_rom.rs`).
const COPY_ROW: u32 = 0x06_E8EE;
/// The frame the battle test writes record 0's unit (the battle starts at about 4500), and the one it writes 4B: written before
/// the battle starts, 4B makes the Saibaman run away at once (`task-1-report.md` §5), so it is written after.
const BEFORE_BATTLE: u64 = 3450;
const AFTER_THE_START: u64 = 4560;

/// The file offset of an address of the ROM (banks of 32 KiB from `$8000`).
fn rom_offset(address: u32) -> usize {
    ((address >> 16) as usize & 0x7F) * 0x8000 + (address as usize & 0xFFFF) - 0x8000
}

/// Byte `offset` of `unit`'s row of `unit_stats` (14 bytes a row).
fn unit_row(rom: &[u8], unit: u8, offset: usize) -> u8 {
    rom[rom_offset(d::UNIT_STATS) + 14 * usize::from(unit) + offset]
}

/// The word of `unit` in the unit name pointer table.
fn unit_name_pointer(rom: &[u8], unit: u8) -> u16 {
    let at = rom_offset(d::UNIT_NAME_POINTERS) + 2 * usize::from(unit);
    u16::from_le_bytes([rom[at], rom[at + 1]])
}

/// The party page's member goes to the one whose list id is `id` (L or R, as far as it takes).
fn to_member(editor: &mut Editor, id: u8) {
    let session = editor.session().unwrap();
    let to = session.members.iter().position(|m| m.id == id).expect("the member is listed");
    let from = session.member;
    let key = if to > from { Key::R } else { Key::L };
    for _ in 0..to.abs_diff(from) {
        editor.key(key);
    }
    assert_eq!(member(editor).id, id);
}

/// The reference battle from power-on to `frame` (`forms_real_rom.rs`).
fn reference_to(rom: &[u8], frame: u64) -> Machine {
    let mut machine = Machine::new(rom.to_vec(), Box::new(MemorySaveStore::default())).unwrap();
    while machine.frame_count() < frame {
        let at = machine.frame_count();
        machine.run_frame(battle_input(at), &mut NullAudio).unwrap();
    }
    machine
}

/// Runs the reference battle's input until the CPU is about to run `address` (`true`), or to frame `until` (`false`)
/// (`forms_real_rom.rs`).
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

/// The return address of the `JSL` that entered the routine the CPU is in (nothing pushed since) (`forms_real_rom.rs`).
fn caller(machine: &Machine) -> u32 {
    let s = usize::from(machine.cpu_registers().s);
    let w = machine.wram();
    (u32::from(w[s + 3]) << 16 | u32::from(w[s + 2]) << 8 | u32::from(w[s + 1])) + 1
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn the_form_table_matches_the_roms_unit_stats() {
    let rom = rom();
    let mut checked = 0;
    for (character, name_pointer) in FORM_CHARACTERS {
        let forms = forms_of(character);
        for form in forms {
            let unit = form.unit;
            assert_eq!(form.class, unit_row(&rom, unit, 0), "unit {unit:02X}: the class is byte 0");
            let defence = unit_row(&rom, unit, 9);
            if unit == 0x3F {
                // The one exception: Gohan's 3F has a defence of 0 in the ROM (a divisor of 0, `forms_real_rom.rs`); the table
                // writes 1E, the fix the game carries for it.
                assert_eq!(
                    (defence, form.defence),
                    (0x00, 0x1E),
                    "unit 3F: the ROM's 0, the table's 1E"
                );
            } else {
                assert_eq!(form.defence, defence, "unit {unit:02X}: the defence is byte 9");
            }
            let pointer = unit_name_pointer(&rom, unit);
            assert_eq!(
                pointer,
                unit_name_pointer(&rom, forms[0].unit),
                "unit {unit:02X}: named as the character's own unit"
            );
            assert_eq!(pointer, name_pointer, "unit {unit:02X}: the name at 02:{name_pointer:04X}");
            println!(
                "character {character} unit {unit:02X} {}: class {} defence {defence:#04X} name 02:{pointer:04X}",
                form.name, form.class
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no form was checked");
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn forms_edited_for_goku_and_vegeta_load_with_their_new_unit_and_nothing_else_moved() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);

    // Slot 0 of the save, with Goku and Vegeta in the party: one who is not is joined at level 20 with his own unit
    // (`game::new_record`, `party_unit_ids`), as the KI test joins Gohan.
    let path = std::env::var("SSD_SAVE_PATH").expect("SSD_SAVE_PATH");
    let mut file = SaveFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut slot = file.slot(0).unwrap();
    let mut party = slot.party();
    for (character, _) in FORM_EDITS {
        if !party.contains(&character) {
            let joined = &catalogue.characters[usize::from(character)];
            let record = game::new_record(joined, 20, forms_of(character)[0].class).unwrap();
            slot.set_record(character, &record).unwrap();
            party.push(character);
            println!("slot 0: character {character} is not in the party; joined at level 20");
        }
    }
    slot.set_party(&party).unwrap();
    file.set_slot(0, &slot).unwrap();
    let before = file.as_bytes().to_vec();
    let opened: Vec<Record> =
        FORM_EDITS.iter().map(|&(character, _)| slot.record(character).unwrap()).collect();
    let edits: Vec<(u8, u8)> = FORM_EDITS
        .iter()
        .zip(&opened)
        .map(|(&(character, wanted), record)| {
            let target = if record.unit_id() == wanted {
                forms_of(character).iter().find(|form| form.unit != wanted).unwrap().unit
            } else {
                wanted
            };
            println!(
                "character {character} opened with +01 {:02X}: to {target:02X}",
                record.unit_id()
            );
            (character, target)
        })
        .collect();

    // The editor: each to his form row, Right (or Left, to a form before the one opened) until the target, then Write.
    let mut editor = Editor::open(&before, &labels, &Sidecar::empty(), [false; 3]).unwrap();
    editor.key(Key::A);
    for (&(character, target), opened) in edits.iter().zip(&opened) {
        to_member(&mut editor, character);
        for _ in 0..5 {
            if editor.session().unwrap().row == Row::Form {
                break;
            }
            editor.key(Key::Up);
        }
        assert_eq!(editor.session().unwrap().row, Row::Form, "character {character}");
        // The row walks a story form first, then the list: a unit off the list is before every form of it.
        let place = |unit: u8| forms_of(character).iter().position(|form| form.unit == unit);
        let key = if place(target) > place(opened.unit_id()) { Key::Right } else { Key::Left };
        for _ in 0..4 {
            if member(&editor).record.unit_id() == target {
                break;
            }
            editor.key(key);
        }
        assert_eq!(member(&editor).record.unit_id(), target, "character {character} in 4 presses");
    }
    let commit = write(&mut editor);
    let written = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    for (&(character, target), opened) in edits.iter().zip(&opened) {
        let form = forms_of(character).iter().find(|form| form.unit == target).unwrap();
        let record = written.record(character).unwrap();
        assert_eq!(record.unit_id(), target, "character {character}: +01");
        assert_eq!(record.0[CLASS_AT], form.class, "character {character}: +1B");
        assert_eq!(record.0[DEFENCE_AT], form.defence, "character {character}: +17");
        let moved: Vec<usize> = differing(opened, &record)
            .into_iter()
            .filter(|at| ![1, CLASS_AT, DEFENCE_AT].contains(at))
            .collect();
        assert!(moved.is_empty(), "character {character}: bytes {moved:x?} moved");
    }
    let (mut bags, mut cheats, mut mods, mut options) =
        (Sidecar::empty(), CheatSidecar::empty(), ModsSidecar::empty(), SlotOptions::empty());
    commit.rekey(&mut Sidecars {
        bags: &mut bags,
        cheats: &mut cheats,
        mods: &mut mods,
        options: &mut options,
    });
    assert!(cheats.marked(0, commit.new_checksum), "the CHEATS badge");

    // The written save opened again: the form row shows the new form, as no change.
    let mut reopened = Editor::open(&commit.sram, &labels, &Sidecar::empty(), [false; 3]).unwrap();
    reopened.key(Key::A);
    for &(character, target) in &edits {
        let form = forms_of(character).iter().find(|form| form.unit == target).unwrap();
        to_member(&mut reopened, character);
        let shown = member(&reopened);
        assert_eq!(shown.record, written.record(character).unwrap());
        assert_eq!(shown.form_name(), form.name, "character {character}");
        assert!(!shown.form_changed() && !shown.changed(), "character {character}: no change");
        let texts: Vec<String> = scene(&reopened).texts().map(|(_, _, t)| t.to_owned()).collect();
        assert!(texts.iter().any(|t| t == form.name), "character {character}: {texts:?}");
        assert!(texts.iter().any(|t| t == "Form"), "character {character}: the note is Form");
        assert!(!texts.iter().any(|t| t.starts_with("was ")), "character {character}: no was");
    }
    assert!(!reopened.changed());
    reopened.key(Key::Start);
    assert!(reopened.take_commit().is_none(), "nothing to write");
    assert_eq!(reopened.notice(), Some("Nothing changed."));

    // The game's own Continue loads them: the new unit, the unit row's class and defence, every other byte as written; the
    // other members as written but for the bytes the load rewrites.
    let machine = continue_machine(&rom, &commit.sram);
    let loaded = |at: u32| -> Vec<u8> {
        (0..RECORD as u32).map(|offset| byte(&machine, at + offset)).collect()
    };
    let moved = |loaded: &[u8], record: &Record| -> Vec<usize> {
        (0..RECORD)
            .filter(|at| !REWRITTEN_ON_LOAD.contains(at) && loaded[*at] != record.0[*at])
            .collect()
    };
    let mut checked = 0;
    for &(character, target) in &edits {
        let at = record_of(&machine, character).expect("he is in the loaded party");
        let record = loaded(at);
        println!(
            "character {character}: loaded +01 {:02X} +17 {:02X} +1B {:02X} +0E {:02X}",
            record[1], record[DEFENCE_AT], record[CLASS_AT], record[0x0E]
        );
        assert_eq!(record[1], target, "character {character}: +01");
        assert_eq!(record[CLASS_AT], unit_row(&rom, target, 0), "character {character}: +1B");
        assert_eq!(record[DEFENCE_AT], unit_row(&rom, target, 9), "character {character}: +17");
        let moved = moved(&record, &written.record(character).unwrap());
        assert!(moved.is_empty(), "character {character}: bytes {moved:x?} moved on the load");
        checked += 1;
    }
    let mut others = 0;
    for id in written.party() {
        if FORM_EDITS.iter().any(|&(character, _)| character == id) {
            continue;
        }
        let at = record_of(&machine, id).expect("the member is in the loaded party");
        let moved = moved(&loaded(at), &written.record(id).unwrap());
        assert!(moved.is_empty(), "member {id}: bytes {moved:x?} moved on the load");
        others += 1;
    }
    println!("other members compared: {others}");
    assert_eq!(checked, 2);
}

#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn every_listed_form_fights_the_reference_battle_without_a_halt() {
    let rom = rom();
    let before = reference_to(&rom, BEFORE_BATTLE);
    let mut after = before.snapshot();
    while after.frame_count() < AFTER_THE_START {
        let frame = after.frame_count();
        after.run_frame(battle_input(frame), &mut NullAudio).unwrap();
    }
    let mut checked = 0;
    for (character, _) in FORM_CHARACTERS {
        for form in forms_of(character) {
            let unit = form.unit;
            let mut machine = if unit == 0x4B { after.snapshot() } else { before.snapshot() };
            let written_at = machine.frame_count();
            machine.write_wram(PARTY + 1, &[unit]).unwrap();
            assert!(
                run_to(&mut machine, COPY_ROW, 12_000),
                "unit {unit:02X}: back on the map within 12,000 frames"
            );
            assert_eq!(
                caller(&machine),
                0x06_E860,
                "unit {unit:02X}: from the map set-up (06:E85C)"
            );
            println!(
                "unit {unit:02X} written at frame {written_at}: the map set-up's copy at frame {}; flags {:02X} +17 {:02X} +1B {:02X}",
                machine.frame_count(),
                byte(&machine, PARTY),
                byte(&machine, PARTY + 0x17),
                byte(&machine, PARTY + 0x1B)
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no form was checked");
}

// ---- Gohan's Super Saiyan 2 (Task 6E) ----

const NORMAL_GOHAN: u8 = 0x09;
const SUPER_GOHAN: u8 = 0x3F;
/// The unit the story gives Gohan on Namek, off his list: the editor names it [`ssd_menus::saveedit::NAMEK_FORM`] and keeps it.
const NAMEK_GOHAN: u8 = 0x42;
/// The defence factor of the normal Gohan, which the Enhanced mode's fix gives 3F (the ROM's row of 3F has 0).
const NORMAL_FACTOR: u8 = 0x1E;
/// Side record A (the party fighter of the turn, or the one hit), the side that acts, and the damage of the turn (24 bits).
const SIDE_A: u32 = 0x7E_1400;
const ACTIVE_SIDE: u32 = 0x7E_14C2;
const DAMAGE: u32 = 0x7E_14CF;
/// `05:B9BD`: just after the damage of a hit is stored (`forms_real_rom.rs`).
const DAMAGE_STORED: u32 = 0x05_B9BD;
/// The return address of the map set-up's call of [`COPY_ROW`] (`06:E85C`): after a load or a battle, on the map.
const COPY_ROW_RETURN: u32 = 0x06_E860;
/// The game mode (0 on the map), and the random battle's countdown and its switch (the regression harness's way to meet a
/// battle, `ssd-game/tests/battle_tempo_real_rom.rs`).
const GAME_MODE: u32 = 0x7E_0024;
const ENCOUNTER_STEPS: u32 = 0x7E_0D8A;
const ENCOUNTER_ON: u32 = 0x7E_0D8B;
/// The cadence of A in the battle met on the map: pressed for 4 frames of every 30, from this offset. Under it, in the battle
/// that `secret-frieza-random-encounter.sav` meets, the enemies hit Gohan in 3F twice and he lives to the end (offsets 0, 3 and 6 to
/// 29 tried, `task-6e-report.md`).
const A_OFFSET: u64 = 16;

/// The two worlds `ssd-app` runs: Classic, the plain machine; Enhanced, the cheats' wrappers and the redirectors of the packs
/// installed with no pack (the machine of `ssd-game/tests/forms_fix_real_rom.rs`), which carries the fix of 3F's defence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum World {
    Classic,
    Enhanced,
}

/// A powered-on machine of `world` with `sram` (when given) as its battery save.
fn machine_in(rom: &[u8], world: World, sram: Option<&[u8]>) -> Machine {
    let mut saves = MemorySaveStore::default();
    if let Some(sram) = sram {
        saves.0.insert("sav".to_owned(), sram.to_vec());
    }
    let mut machine = Machine::new(rom.to_vec(), Box::new(saves)).unwrap();
    if world == World::Enhanced {
        let mut table = HookTable::new();
        ssd_game::cheats::install(&mut table);
        ssd_game::mods::install(&mut table);
        machine.set_hook_table(Some(table));
    }
    machine
}

/// The game's Continue of `sram`'s slot 1 in `world`.
fn continued_in(rom: &[u8], world: World, sram: &[u8]) -> Machine {
    let mut machine = machine_in(rom, world, Some(sram));
    for pad in ssd_game::scripts::parse_timeline(CONTINUE).unwrap() {
        machine.run_frame(pad, &mut NullAudio).unwrap();
    }
    machine
}

/// The save at the path of the environment variable `var` with Gohan in slot 0's party: one whose party has no Gohan is given
/// him at level 20 with his own unit, as the Goku and Vegeta test joins them. Also the record Gohan has in it, and whether he
/// was joined.
fn save_with_gohan(catalogue: &Catalogue, var: &str) -> (Vec<u8>, Record, bool) {
    let path = std::env::var(var).unwrap_or_else(|_| panic!("{var}"));
    let mut file = SaveFile::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let mut slot = file.slot(0).unwrap();
    let mut party = slot.party();
    let joined = !party.contains(&GOHAN);
    if joined {
        let gohan = &catalogue.characters[usize::from(GOHAN)];
        let record = game::new_record(gohan, 20, forms_of(GOHAN)[0].class).unwrap();
        slot.set_record(GOHAN, &record).unwrap();
        party.push(GOHAN);
        slot.set_party(&party).unwrap();
        file.set_slot(0, &slot).unwrap();
    }
    (file.as_bytes().to_vec(), slot.record(GOHAN).unwrap(), joined)
}

/// An editor on `sram` with slot 1 open, on Gohan's form row.
fn on_gohans_form_row(sram: &[u8], labels: &ssd_menus::view::Labels) -> Editor {
    let mut editor = Editor::open(sram, labels, &Sidecar::empty(), [false; 3]).unwrap();
    editor.key(Key::A);
    to_member(&mut editor, GOHAN);
    for _ in 0..5 {
        if editor.session().unwrap().row == Row::Form {
            break;
        }
        editor.key(Key::Up);
    }
    assert_eq!(editor.session().unwrap().row, Row::Form, "Gohan has a form row");
    editor
}

/// The editor on `sram`: Gohan's form row, Right or Left until his unit is `target`, then Write.
fn gohan_edited_to(
    sram: &[u8],
    labels: &ssd_menus::view::Labels,
    target: u8,
) -> ssd_menus::saveedit::Commit {
    let mut editor = on_gohans_form_row(sram, labels);
    // A unit off the list is before every form of it.
    let place = |unit: u8| forms_of(GOHAN).iter().position(|form| form.unit == unit);
    let key = if place(target) > place(member(&editor).record.unit_id()) {
        Key::Right
    } else {
        Key::Left
    };
    for _ in 0..4 {
        if member(&editor).record.unit_id() == target {
            break;
        }
        editor.key(key);
    }
    assert_eq!(member(&editor).record.unit_id(), target, "Gohan to {target:02X} in 4 presses");
    write(&mut editor)
}

/// The 32 bytes of the record at `at` in work RAM.
fn loaded(machine: &Machine, at: u32) -> Vec<u8> {
    (0..RECORD as u32).map(|offset| byte(machine, at + offset)).collect()
}

/// The offsets at which a loaded record differs from the one written, but for the bytes the load rewrites.
fn moved_on_load(loaded: &[u8], written: &Record) -> Vec<usize> {
    (0..RECORD)
        .filter(|at| !REWRITTEN_ON_LOAD.contains(at) && loaded[*at] != written.0[*at])
        .collect()
}

/// The 24-bit damage of the turn.
fn damage(machine: &Machine) -> u32 {
    u32::from(word(machine, DAMAGE)) | u32::from(byte(machine, DAMAGE + 2)) << 16
}

/// What a battle met on the map showed: every enemy hit (the unit hit and its damage), whether the map set-up ran again from
/// `06:E85C` and at which frame, and Gohan's unit, defence and class as that set-up's copy wrote them (`None` when he is no
/// longer in the party: a member knocked out leaves it).
#[derive(Debug)]
struct Fought {
    enemy_hits: Vec<(u8, u32)>,
    back_on_the_map: Option<u64>,
    after: Option<(u8, u8, u8)>,
}

impl Fought {
    /// The damage of the enemy hits on `unit`.
    fn hits_on(&self, unit: u8) -> Vec<u32> {
        self.enemy_hits.iter().filter(|hit| hit.0 == unit).map(|hit| hit.1).collect()
    }
}

/// From the map of a loaded save: a random battle as the regression harness meets one (its switch on, a short countdown,
/// walking left and right), then A for 4 frames of every 30 (from [`A_OFFSET`]) until the map set-up runs again from
/// `06:E85C` (at most `budget` frames). Every enemy hit is noted at the store of its damage. At the map set-up's copy Gohan's
/// `+17` and `+1B` are cleared, so what is there 30 frames later is what the copy wrote.
fn battle_on_the_map(machine: &mut Machine, budget: u64) -> Fought {
    let step = |machine: &mut Machine, pad: Joypad| machine.run_frame(pad, &mut NullAudio).unwrap();
    let mode = |machine: &Machine| byte(machine, GAME_MODE) & 0x7F;
    let start = machine.frame_count();
    while mode(machine) != 0 && machine.frame_count() < start + 2000 {
        step(machine, Joypad::default());
    }
    assert_eq!(mode(machine), 0, "on the map after the load");
    let mut walked = 0_u64;
    while !ssd_game::gameplay::in_battle(machine.wram()) && walked < 6000 {
        if mode(machine) == 0 {
            machine.write_wram(ENCOUNTER_ON, &[1]).unwrap();
            machine.write_wram(ENCOUNTER_STEPS, &[16]).unwrap();
        }
        let right = (walked / 24).is_multiple_of(2);
        step(machine, Joypad { right, left: !right, ..Joypad::default() });
        walked += 1;
    }
    assert!(ssd_game::gameplay::in_battle(machine.wram()), "a battle comes within 6000 frames");
    println!("a battle met at frame {} after {walked} frames of walking", machine.frame_count());
    machine.set_breakpoint(DAMAGE_STORED);
    machine.set_breakpoint(COPY_ROW);
    let stops = Stops { frame_end: true, breakpoint: true, ..Stops::default() };
    let one = Stops { instructions: Some(1), ..Stops::default() };
    let end = machine.frame_count() + budget;
    let mut enemy_hits = Vec::new();
    let mut back_on_the_map = None;
    while machine.frame_count() < end {
        let pad = Joypad { a: (machine.frame_count() + A_OFFSET) % 30 < 4, ..Joypad::default() };
        let mut input = |_frame: u64| pad;
        let Stopped::Breakpoint { .. } =
            machine.run(&stops, &mut input, &mut NullAudio, 1).unwrap()
        else {
            continue;
        };
        let registers = machine.cpu_registers();
        if u32::from(registers.pbr) << 16 | u32::from(registers.pc) == COPY_ROW {
            if caller(machine) == COPY_ROW_RETURN {
                back_on_the_map = Some(machine.frame_count());
                break;
            }
        } else if byte(machine, ACTIVE_SIDE) & 1 == 1 {
            enemy_hits.push((byte(machine, SIDE_A + 1), damage(machine)));
        }
        machine.run(&one, &mut input, &mut NullAudio, 1).unwrap();
    }
    machine.clear_breakpoint(DAMAGE_STORED);
    machine.clear_breakpoint(COPY_ROW);
    let mut after = None;
    if back_on_the_map.is_some()
        && let Some(gohan) = record_of(machine, GOHAN)
    {
        machine.write_wram(gohan + DEFENCE_AT as u32, &[0]).unwrap();
        machine.write_wram(gohan + CLASS_AT as u32, &[0]).unwrap();
        for _ in 0..30 {
            step(machine, Joypad::default());
        }
        after = Some((
            byte(machine, gohan + 1),
            byte(machine, gohan + DEFENCE_AT as u32),
            byte(machine, gohan + CLASS_AT as u32),
        ));
    }
    Fought { enemy_hits, back_on_the_map, after }
}

/// Points 1, 2 and 5 of Task 6E: Gohan edited to Super Saiyan 2 and written; opened again, the row shows it as no change; the
/// game's Continue loads him as 3F with the ROM's class, with the normal Gohan's defence in Enhanced and the ROM's 0 in Classic,
/// every other byte (and every other member) as written. Prints the unit Gohan has in the save.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn gohan_edited_to_super_saiyan_2_loads_with_the_normal_defence_in_the_enhanced_mode_only() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let (before, opened, joined) = save_with_gohan(&catalogue, "SSD_SAVE_PATH");
    println!(
        "Gohan in the save: unit {:02X} +17 {:02X} +1B {:02X}{}",
        opened.unit_id(),
        opened.0[DEFENCE_AT],
        opened.0[CLASS_AT],
        if joined { " (not in the party: joined at level 20)" } else { "" }
    );

    // Written: 3F, the table's class and defence (the ROM's 6, and 1E for the ROM's 0), the rest as opened.
    let commit = gohan_edited_to(&before, &labels, SUPER_GOHAN);
    let slot = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    let written = slot.record(GOHAN).unwrap();
    assert_eq!(
        (written.unit_id(), written.0[CLASS_AT], written.0[DEFENCE_AT]),
        (SUPER_GOHAN, unit_row(&rom, SUPER_GOHAN, 0), NORMAL_FACTOR),
        "written +01, +1B, +17"
    );
    let moved: Vec<usize> = differing(&opened, &written)
        .into_iter()
        .filter(|at| ![1, CLASS_AT, DEFENCE_AT].contains(at))
        .collect();
    assert!(moved.is_empty(), "bytes {moved:x?} moved in the write");

    // Opened again: the row shows Super Saiyan 2 with the preview note under it, and nothing has changed.
    let mut reopened = on_gohans_form_row(&commit.sram, &labels);
    let shown = member(&reopened);
    assert_eq!(shown.record, written);
    assert_eq!(shown.form_name(), "Super Saiyan 2");
    assert!(shown.form_preview(), "3F is a preview");
    assert!(!shown.form_changed() && !shown.changed(), "no change");
    let texts: Vec<String> = scene(&reopened).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(texts.iter().any(|t| t == "Super Saiyan 2"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Form, preview"), "the note under the row: {texts:?}");
    assert!(!reopened.changed());
    reopened.key(Key::Start);
    assert!(reopened.take_commit().is_none(), "nothing to write");
    assert_eq!(reopened.notice(), Some("Nothing changed."));

    // The game's Continue in each world.
    let mut gohans = Vec::new();
    let mut others = Vec::new();
    for world in [World::Enhanced, World::Classic] {
        let machine = continued_in(&rom, world, &commit.sram);
        let at = record_of(&machine, GOHAN).expect("Gohan is in the loaded party");
        let record = loaded(&machine, at);
        println!(
            "{world:?}: Gohan loaded +01 {:02X} +17 {:02X} +1B {:02X} +0E {:02X}",
            record[1], record[DEFENCE_AT], record[CLASS_AT], record[0x0E]
        );
        let defence = match world {
            World::Enhanced => NORMAL_FACTOR,
            World::Classic => unit_row(&rom, SUPER_GOHAN, 9),
        };
        assert_eq!(
            (record[1], record[CLASS_AT], record[DEFENCE_AT]),
            (SUPER_GOHAN, unit_row(&rom, SUPER_GOHAN, 0), defence),
            "{world:?}: +01, +1B, +17"
        );
        let moved = moved_on_load(&record, &written);
        assert!(moved.is_empty(), "{world:?}: bytes {moved:x?} of Gohan moved on the load");
        let mut members = Vec::new();
        for id in slot.party().into_iter().filter(|&id| id != GOHAN) {
            let at = record_of(&machine, id).expect("the member is in the loaded party");
            let record = loaded(&machine, at);
            let moved = moved_on_load(&record, &slot.record(id).unwrap());
            assert!(moved.is_empty(), "{world:?}: member {id}: bytes {moved:x?} moved on the load");
            members.push((id, record));
        }
        gohans.push(record);
        others.push(members);
    }
    // Classic loads the same as Enhanced but for Gohan's defence: the fix acts in Enhanced alone.
    assert_eq!(unit_row(&rom, SUPER_GOHAN, 9), 0, "the ROM's defence of 3F");
    let apart: Vec<usize> = (0..RECORD).filter(|&at| gohans[0][at] != gohans[1][at]).collect();
    assert_eq!(apart, [DEFENCE_AT], "Gohan: Enhanced and Classic differ in +17 alone");
    assert_eq!(others[0], others[1], "the other members load the same in both worlds");
    println!("other members compared: {}", others[0].len());
}

/// Point 6: Gohan edited to 3F, written, then edited back to the normal Gohan and written: he loads as the ROM's 09 (its class
/// and defence), every other byte as first opened.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn gohan_edited_back_from_super_saiyan_2_loads_as_the_roms_normal_gohan() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let (before, opened, _) = save_with_gohan(&catalogue, "SSD_SAVE_PATH");
    let super_2 = gohan_edited_to(&before, &labels, SUPER_GOHAN);
    let commit = gohan_edited_to(&super_2.sram, &labels, NORMAL_GOHAN);
    let written =
        SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap().record(GOHAN).unwrap();
    let normal = (NORMAL_GOHAN, unit_row(&rom, NORMAL_GOHAN, 0), unit_row(&rom, NORMAL_GOHAN, 9));
    assert_eq!((written.unit_id(), written.0[CLASS_AT], written.0[DEFENCE_AT]), normal, "written");
    let moved: Vec<usize> = differing(&opened, &written)
        .into_iter()
        .filter(|at| ![1, CLASS_AT, DEFENCE_AT].contains(at))
        .collect();
    assert!(moved.is_empty(), "bytes {moved:x?} moved over the two writes");
    let mut checked = 0;
    for world in [World::Enhanced, World::Classic] {
        let machine = continued_in(&rom, world, &commit.sram);
        let record = loaded(&machine, record_of(&machine, GOHAN).expect("Gohan is loaded"));
        println!(
            "{world:?}: Gohan loaded +01 {:02X} +17 {:02X} +1B {:02X}",
            record[1], record[DEFENCE_AT], record[CLASS_AT]
        );
        assert_eq!((record[1], record[CLASS_AT], record[DEFENCE_AT]), normal, "{world:?}");
        let moved = moved_on_load(&record, &written);
        assert!(moved.is_empty(), "{world:?}: bytes {moved:x?} moved on the load");
        checked += 1;
    }
    assert_eq!(checked, 2);
}

/// Point 7 (a fixture, not a save of the game: no save at hand has Gohan in 42): Gohan's record made unit 42. The row names it
/// `Normal (Namek)`; Right goes to the normal Gohan and Left back to 42, no change; a level changed and written keeps 42 and its
/// two bytes; the game loads him as 42.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save (SSD_SAVE_PATH)"]
fn gohans_namek_unit_is_named_kept_and_chosen_back() {
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let (before, _, _) = save_with_gohan(&catalogue, "SSD_SAVE_PATH");
    let mut file = SaveFile::from_bytes(&before).unwrap();
    let mut slot = file.slot(0).unwrap();
    let mut namek = slot.record(GOHAN).unwrap();
    namek.set_unit_id(NAMEK_GOHAN);
    namek.0[CLASS_AT] = unit_row(&rom, NAMEK_GOHAN, 0);
    namek.0[DEFENCE_AT] = unit_row(&rom, NAMEK_GOHAN, 9);
    slot.set_record(GOHAN, &namek).unwrap();
    file.set_slot(0, &slot).unwrap();
    let sram = file.as_bytes().to_vec();

    let mut editor = on_gohans_form_row(&sram, &labels);
    assert_eq!(member(&editor).form_name(), ssd_menus::saveedit::NAMEK_FORM);
    assert!(!member(&editor).form_preview());
    let texts: Vec<String> = scene(&editor).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(texts.iter().any(|t| t == ssd_menus::saveedit::NAMEK_FORM), "{texts:?}");
    editor.key(Key::Right);
    assert_eq!(member(&editor).record.unit_id(), NORMAL_GOHAN, "Right: the normal Gohan");
    assert!(member(&editor).form_changed());
    editor.key(Key::Left);
    assert_eq!(member(&editor).record, namek, "Left: back to 42 as it was");
    assert!(!member(&editor).changed() && !editor.changed(), "no change");

    // A level more, written: 42 and its class and defence as they were.
    editor.key(Key::Down);
    assert_eq!(editor.session().unwrap().row, Row::Level);
    editor.key(Key::Right);
    let commit = write(&mut editor);
    let written =
        SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap().record(GOHAN).unwrap();
    assert_eq!(written.level(), namek.level() + 1, "the level changed");
    for at in [1, CLASS_AT, DEFENCE_AT] {
        assert_eq!(written.0[at], namek.0[at], "+{at:02X} kept");
    }
    let machine = continued_in(&rom, World::Enhanced, &commit.sram);
    let record = loaded(&machine, record_of(&machine, GOHAN).expect("Gohan is loaded"));
    println!(
        "Gohan in 42 loaded: +01 {:02X} +17 {:02X} +1B {:02X}",
        record[1], record[DEFENCE_AT], record[CLASS_AT]
    );
    assert_eq!(record[1], NAMEK_GOHAN, "the game loads 42");
    let moved = moved_on_load(&record, &written);
    assert!(moved.is_empty(), "bytes {moved:x?} moved on the load");
}

/// Point 3: Gohan edited to 3F in a save whose map meets random battles (`SSD_ENCOUNTER_SAVE_PATH`:
/// `secret-frieza-random-encounter.sav`), loaded by the game's Continue in Enhanced, fights the battle met on the map back to
/// the map; the enemies' hits on him are of the size of their hits on the normal Gohan of the same save, and the map set-up
/// after the battle gives him the normal Gohan's defence again. In Classic, the same battle's first hit on him is 16 777 215.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH) and a save with random battles on its map (SSD_ENCOUNTER_SAVE_PATH)"]
fn gohan_in_super_saiyan_2_from_an_edited_save_fights_a_battle_met_on_the_map_in_the_enhanced_mode()
{
    let rom = rom();
    let catalogue = Catalogue::from_rom(&rom).unwrap();
    let labels = ssd_catalogue::menu_labels(&catalogue);
    let (before, opened, joined) = save_with_gohan(&catalogue, "SSD_ENCOUNTER_SAVE_PATH");
    assert!(!joined, "the save's own Gohan");
    assert_eq!(opened.unit_id(), NORMAL_GOHAN);
    let commit = gohan_edited_to(&before, &labels, SUPER_GOHAN);

    let mut machine = continued_in(&rom, World::Enhanced, &commit.sram);
    let gohan = record_of(&machine, GOHAN).expect("Gohan is loaded");
    assert_eq!(
        (byte(&machine, gohan + 1), byte(&machine, gohan + DEFENCE_AT as u32)),
        (SUPER_GOHAN, NORMAL_FACTOR),
        "loaded"
    );
    let fought = battle_on_the_map(&mut machine, 30_000);
    println!("Enhanced, Gohan in 3F: {fought:?}");
    let mut normal_machine = continued_in(&rom, World::Enhanced, &before);
    let normal = battle_on_the_map(&mut normal_machine, 30_000);
    println!("Enhanced, Gohan in 09 (the save as it is): {normal:?}");

    assert!(fought.back_on_the_map.is_some(), "the battle ends and the map is back");
    let hits = fought.hits_on(SUPER_GOHAN);
    let normal_hits = normal.hits_on(NORMAL_GOHAN);
    assert!(!hits.is_empty(), "an enemy hits Gohan in 3F");
    assert!(!normal_hits.is_empty(), "an enemy hits Gohan in 09");
    let largest = *normal_hits.iter().max().unwrap();
    for &hit in &hits {
        assert!(
            hit > 0 && hit <= 2 * largest,
            "a hit of {hit} on 3F, against at most {largest} on 09"
        );
    }
    assert_eq!(
        fought.after,
        Some((SUPER_GOHAN, NORMAL_FACTOR, unit_row(&rom, SUPER_GOHAN, 0))),
        "after the battle: still 3F, the defence of the fix, the ROM's class"
    );

    let mut classic = continued_in(&rom, World::Classic, &commit.sram);
    let classic = battle_on_the_map(&mut classic, 30_000);
    println!("Classic, Gohan in 3F: {classic:?}");
    assert_eq!(classic.hits_on(SUPER_GOHAN).first(), Some(&0xFF_FFFF), "Classic: a divisor of 0");
}

/// The battle menu's choice of a special move for record 0 in the reference battle, from frame 4740 (`forms_real_rom.rs`): A
/// (record 0), Right twice (the third card of the reference hand, which opens the move list), A, Down `downs` times, A, A (the
/// target).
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

/// Gohan's plain attack, Energy Wave and Masenko (`forms_real_rom.rs`): the command, the name, the Downs of the move list
/// (none for the plain attack), and the damage 6A measured each does to the reference battle's Saibaman from record 0 in 3F and
/// in 09 (`task-6a-report.md` section 3, record 0 made the unit at frame 3450 with `+17` 1E).
const GOHANS_MOVES: [(u8, &str, Option<usize>, u32, u32); 3] = [
    (0x00, "plain attack", None, 28, 15),
    (0x39, "Energy Wave", Some(0), 163, 143),
    (0x11, "Masenko", Some(1), 327, 178),
];

/// How record 0 of the reference battle becomes Gohan: as 6A made him (at frame 3450, after the map set-up, the unit's class
/// and a defence of 1E written), or at the entry of the map set-up's copy that precedes the battle (frame 3134, where the game
/// builds record 0; its `+17` and `+1B` cleared, so the game's own copy, the fix included, writes them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MadeGohan {
    As6A,
    ThroughTheCopy,
}

/// The reference battle in Enhanced at frame 3450 with record 0 made `unit` by `how`, with 48 KI (Masenko costs 15, the
/// reference Goku has 12).
fn reference_gohan(rom: &[u8], unit: u8, how: MadeGohan) -> Machine {
    let mut machine = machine_in(rom, World::Enhanced, None);
    if how == MadeGohan::ThroughTheCopy {
        assert!(run_to(&mut machine, COPY_ROW, BEFORE_BATTLE), "the map set-up before the battle");
        assert_eq!(caller(&machine), COPY_ROW_RETURN, "from 06:E85C");
        machine.write_wram(PARTY + 1, &[unit]).unwrap();
        machine.write_wram(PARTY + DEFENCE_AT as u32, &[0]).unwrap();
        machine.write_wram(PARTY + CLASS_AT as u32, &[0]).unwrap();
    }
    while machine.frame_count() < BEFORE_BATTLE {
        let frame = machine.frame_count();
        machine.run_frame(battle_input(frame), &mut NullAudio).unwrap();
    }
    if how == MadeGohan::As6A {
        machine.write_wram(PARTY + 1, &[unit]).unwrap();
        machine.write_wram(PARTY + CLASS_AT as u32, &[unit_row(rom, unit, 0)]).unwrap();
        machine.write_wram(PARTY + DEFENCE_AT as u32, &[NORMAL_FACTOR]).unwrap();
    }
    assert_eq!(
        (byte(&machine, PARTY + 1), byte(&machine, PARTY + 0x17), byte(&machine, PARTY + 0x1B)),
        (unit, NORMAL_FACTOR, unit_row(rom, unit, 0)),
        "unit {unit:02X} {how:?}: record 0 before the battle"
    );
    machine.write_wram(PARTY + 5, &[0x30, 0]).unwrap();
    machine.write_wram(PARTY + 0x0C, &[0x30, 0]).unwrap();
    machine
}

/// Point 4: in Enhanced, record 0 of the reference battle as Gohan in 3F and in 09 uses each of his moves from the battle
/// menu, Masenko too: the battle ends back on the map, and the damage is a real one. Made as 6A made him, the damage is the one
/// 6A measured; made through the game's copy before the battle, 3F hits harder than 09 with every move.
#[test]
#[ignore = "needs the ROM (SSD_ROM_PATH)"]
fn gohans_super_saiyan_2_uses_each_of_his_moves_in_the_enhanced_mode_without_a_halt() {
    let rom = rom();
    let mut dealt_by = std::collections::BTreeMap::new();
    let mut checked = 0;
    for how in [MadeGohan::As6A, MadeGohan::ThroughTheCopy] {
        for unit in [SUPER_GOHAN, NORMAL_GOHAN] {
            let set_up = reference_gohan(&rom, unit, how);
            for (command, name, downs, super_2, normal) in GOHANS_MOVES {
                let menu = downs.map(move_menu);
                let menu = menu.as_deref();
                let mut machine = set_up.snapshot();
                let mut hit = None;
                while run_to_with(
                    &mut machine,
                    DAMAGE_STORED,
                    ssd_game::scripts::BATTLE_FRAMES,
                    menu,
                ) {
                    if byte(&machine, ACTIVE_SIDE) & 1 == 0 && byte(&machine, SIDE_A + 1) == unit {
                        hit = Some((
                            machine.frame_count(),
                            damage(&machine),
                            byte(&machine, PARTY + 0x12),
                        ));
                        break;
                    }
                }
                let (at, dealt, chosen) =
                    hit.unwrap_or_else(|| panic!("unit {unit:02X} {how:?} {name}: no hit"));
                assert!(
                    run_to_with(&mut machine, COPY_ROW, 12_000, menu),
                    "unit {unit:02X} {how:?} {name}: the battle ends"
                );
                assert_eq!(caller(&machine), COPY_ROW_RETURN, "from the map set-up (06:E85C)");
                println!(
                    "unit {unit:02X} {how:?} {name}: hit at frame {at}, command {chosen:02X}, damage {dealt}; back on the map \
                     at frame {}; +17 {:02X}",
                    machine.frame_count(),
                    byte(&machine, PARTY + 0x17)
                );
                // Energy Wave is chosen as 39 and hits as 0A (`forms_real_rom.rs`).
                assert_eq!(chosen, if command == 0x39 { 0x0A } else { command }, "the command");
                assert!(dealt > 0 && dealt < 0xFF_FFFF, "unit {unit:02X} {how:?} {name}: {dealt}");
                if how == MadeGohan::As6A {
                    let measured = if unit == SUPER_GOHAN { super_2 } else { normal };
                    assert_eq!(dealt, measured, "unit {unit:02X} {name}: the damage 6A measured");
                }
                dealt_by.insert((how as u8, unit, command), dealt);
                if unit == SUPER_GOHAN {
                    checked += 1;
                }
            }
        }
    }
    for (command, name, ..) in GOHANS_MOVES {
        let how = MadeGohan::ThroughTheCopy as u8;
        assert!(
            dealt_by[&(how, SUPER_GOHAN, command)] > dealt_by[&(how, NORMAL_GOHAN, command)],
            "{name}: 3F hits harder through the copy"
        );
    }
    assert_eq!(checked, 6, "the three moves of 3F, made both ways");
}
