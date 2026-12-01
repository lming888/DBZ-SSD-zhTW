use super::*;
use crate::cheats::CheatSidecar;
use crate::draw::{Align, DrawList, Op, Rect};
use crate::layout::{HEIGHT, SMALL_TEXT, WIDTH};
use crate::mods_state::{ModState, ModsSidecar};
use crate::options::Values;
use crate::view::{CharacterLabel, ObjectLabel};

/// The table of a test character: BP of level `n` is `100 n`, but level 20 is 8050 and level 30 is 16409 (the owner's example
/// for Gohan), HP is `10 n`, KI is `2 n`, EXP starts at `n * n * 10`.
fn growth(cap: u8, min: u8) -> Growth {
    let levels = 1..=u32::from(cap);
    // Rising: 402.5 a level up to 20 (8050 at 20), then 835.9 up to 30 (16409), then 900.
    let bp: Vec<u32> = levels
        .clone()
        .map(|n| match n {
            ..=20 => n * 402 + n / 2,
            21..=30 => 8050 + (n - 20) * 8359 / 10,
            _ => 16409 + (n - 30) * 900,
        })
        .collect();
    Growth {
        bp,
        max_hp: levels.clone().map(|n| (n * 10) as u16).collect(),
        max_ki: levels.clone().map(|n| (n * 2) as u16).collect(),
        exp: levels.clone().map(|n| n * n * 10).collect(),
        byte_0e: levels.map(|n| (n % 7) as u8).collect(),
        cap,
        min,
    }
}

fn labels() -> Labels {
    let names = [
        "Goku", "Gohan", "Piccolo", "Krillin", "Tien", "Yamcha", "Chiaotzu", "Vegeta", "Nail",
        "Tsumuri", "Maima", "Dende",
    ];
    let characters = names
        .iter()
        .enumerate()
        .map(|(id, name)| CharacterLabel {
            name: (*name).to_owned(),
            face: Some(id as u8),
            class: None,
        })
        .collect();
    let objects = (0..OBJECTS as u8)
        .map(|id| ObjectLabel {
            name: format!("Obj{id}"),
            attribute: if id == 26 { 0x21 } else { 0xC9 },
            story: id == 26,
            ally: id % 2 == 0,
            help: vec![format!("Help {id}")],
            ..ObjectLabel::default()
        })
        .collect();
    let mut growth_table = vec![growth(47, 1), growth(48, 1), growth(47, 1)];
    growth_table.extend((3..7).map(|_| growth(48, 1)));
    growth_table.push(growth(47, 17)); // Vegeta
    growth_table.extend([Growth::default(), Growth::default(), Growth::default()]); // Nail, Tsumuri, Maima
    growth_table.push(growth(3, 1)); // Dende
    Labels { characters, objects, growth: growth_table, ..Labels::default() }
}

fn record(id: u8, level: u8, bp: u32) -> Record {
    let mut r = Record::blank();
    r.set_flags(0xC0);
    r.set_unit_id(id);
    r.set_character_id(id);
    r.set_level(level);
    r.set_bp(bp);
    r.set_max_hp(1);
    r.set_hp(1);
    r.set_max_ki(2 * u16::from(level));
    r.set_ki(2 * u16::from(level));
    r
}

/// A cartridge whose slot 0 holds Goku (LV 10) and Gohan (LV 20, 8050 BP, the game's own), five items and 120 zeni.
fn cartridge() -> Vec<u8> {
    let mut file = SaveFile::blank();
    let mut slot = Slot::empty();
    slot.set_record(0, &record(0, 10, 1000)).unwrap();
    slot.set_record(1, &record(1, 20, 8050)).unwrap();
    slot.set_party(&[0, 1]).unwrap();
    let items: Vec<(Item, u16)> = [2_u8, 2, 4, 33, 15]
        .iter()
        .map(|&id| (Item { id, attr: 0xC8 }, if id == 15 { 0x9600 } else { 0 }))
        .collect();
    slot.set_item_list(&items).unwrap();
    slot.set_zeni(120).unwrap();
    file.set_slot(0, &slot).unwrap();
    file.as_bytes().to_vec()
}

fn editor() -> Editor {
    Editor::open(&cartridge(), &labels(), &Sidecar::empty(), [false; 3]).unwrap()
}

/// An editor on slot 0, on Gohan.
fn on_gohan() -> Editor {
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::R);
    assert_eq!(e.session().unwrap().members[e.session().unwrap().member].id, 1);
    e
}

fn gohan(e: &Editor) -> Record {
    e.session().unwrap().members[1].record
}

#[test]
fn the_picker_shows_the_slots_and_opens_a_game_only() {
    let mut e = editor();
    assert!(matches!(e.cards()[0], Card::Game { .. }));
    assert_eq!(e.cards()[1], Card::Empty);
    let Card::Game { summary, cheats } = &e.cards()[0] else { panic!() };
    assert_eq!((summary.level, summary.zeni, summary.items, *cheats), (10, 120, 5, false));
    e.key(Key::Down);
    e.key(Key::A);
    assert_eq!(e.stage(), Stage::Slots, "an empty slot does not open");
    e.key(Key::Up);
    e.key(Key::A);
    assert_eq!(e.stage(), Stage::Edit);
    assert_eq!(e.session().unwrap().members.len(), 2);
}

#[test]
fn a_damaged_slot_is_refused_with_its_line() {
    let mut sram = cartridge();
    sram[SLOT_BASES[0] + 5] ^= 0xFF;
    sram[SLOT_BASES[0] + ssd_save::BACKUP_OFFSET + 5] ^= 0xFF;
    let mut e = Editor::open(&sram, &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    assert_eq!(e.cards()[0], Card::Damaged);
    e.key(Key::A);
    assert_eq!(e.stage(), Stage::Slots);
    assert_eq!(e.notice(), Some("Slot 01 is damaged and cannot be edited."));
}

#[test]
fn a_level_change_sets_the_stats_from_the_rows_and_the_bp_to_the_table_plus_the_delta() {
    let mut e = on_gohan();
    // 10 presses up from 20 to 30: BP is the table's 16409, HP and KI full, EXP at the start of the level.
    for _ in 0..10 {
        e.key(Key::Right);
    }
    let r = gohan(&e);
    assert_eq!((r.level(), r.bp()), (30, 16409));
    assert_eq!((r.max_hp(), r.hp(), r.max_ki(), r.ki(), r.exp()), (300, 300, 60, 60, 9000));
    // Down to BP, +3000 by hand.
    e.key(Key::Down);
    for _ in 0..3000 {
        e.key(Key::Right);
    }
    assert_eq!(gohan(&e).bp(), 19409);
    let g = e.labels().growth[1].clone();
    assert_eq!(delta_of(&g, &gohan(&e)), 3000);
    // Back on the level row: the delta follows the level.
    e.key(Key::Up);
    e.key(Key::Left);
    let r = gohan(&e);
    let table29 = e.labels().growth[1].bp[28];
    assert_eq!((r.level(), r.bp()), (29, table29 + 3000));
    // Y on the BP row: the level's own value.
    e.key(Key::Down);
    e.key(Key::Y);
    assert_eq!(gohan(&e).bp(), table29);
    assert_eq!(delta_of(&g, &gohan(&e)), 0);
}

#[test]
fn the_originals_level_up_adds_the_row_so_the_delta_survives_it() {
    // The game's level-up adds the row of the new level to the record's BP (`03:851B`).
    let g = growth(48, 1);
    let mut r = record(1, 20, 8050 + 3000);
    let before = delta_of(&g, &r);
    for level in 21..=30_u8 {
        let gain = g.bp[usize::from(level) - 1] - g.bp[usize::from(level) - 2];
        // The original's add, with the 24-bit wrap of the record.
        r.set_bp((r.bp() + gain) & 0xFF_FFFF);
        r.set_level(level);
    }
    assert_eq!(r.bp(), 16409 + 3000);
    assert_eq!(delta_of(&g, &r), before, "the delta is the same after ten level-ups");
    // A negative delta is kept too.
    let mut low = record(1, 20, 8050 - 1000);
    let gain = g.bp[20] - g.bp[19];
    low.set_bp(low.bp() + gain);
    low.set_level(21);
    assert_eq!(delta_of(&g, &low), -1000);
}

#[test]
fn the_caps_the_floor_and_the_fixed_levels_are_refused_with_their_lines() {
    let mut e = editor();
    e.key(Key::A);
    // Goku (cap 47) at 10: up to 47, then refused.
    for _ in 0..40 {
        e.key(Key::Right);
    }
    assert_eq!(e.session().unwrap().members[0].record.level(), 47);
    assert_eq!(e.notice(), Some("Goku stops at LV 47."));
    // Gohan stops at 48.
    e.key(Key::R);
    for _ in 0..40 {
        e.key(Key::Right);
    }
    assert_eq!(gohan(&e).level(), 48);
    assert_eq!(e.notice(), Some("Gohan stops at LV 48."));
    // The first row is LV 1.
    for _ in 0..60 {
        e.key(Key::Left);
    }
    assert_eq!(gohan(&e).level(), 1);
    assert_eq!(e.notice(), Some("Gohan starts at LV 1."));
    // Vegeta starts at 17, Dende stops at 3, Nail has no table.
    let g = |id: usize| e.labels().growth[id].clone();
    assert_eq!((g(7).min, g(11).cap, g(8).has_levels()), (17, 3, false));
}

#[test]
fn a_member_without_a_level_table_edits_the_bp_only() {
    let mut sram = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = sram.slot(0).unwrap();
    slot.set_record(8, &record(8, 36, 5000)).unwrap();
    slot.set_party(&[0, 8]).unwrap();
    sram.set_slot(0, &slot).unwrap();
    let mut e = Editor::open(sram.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    e.key(Key::R);
    e.key(Key::Right);
    assert_eq!(e.notice(), Some("Nail has no level table."));
    assert_eq!(e.session().unwrap().members[1].record.level(), 36);
    e.key(Key::Down);
    e.key(Key::Right);
    assert_eq!(e.session().unwrap().members[1].record.bp(), 5001);
}

#[test]
fn the_bp_is_held_between_zero_and_nine_million_nine_hundred_ninety_nine_thousand() {
    let mut e = on_gohan();
    e.key(Key::Down);
    e.change_bp(i64::from(BP_MAX));
    assert_eq!(gohan(&e).bp(), BP_MAX);
    assert_eq!(e.notice(), Some("BP stops at 9999999."));
    e.change_bp(-20_000_000);
    assert_eq!(gohan(&e).bp(), 0);
    // Holding the right key accelerates: after the delay the steps are 1, then 10, 100 and 1000.
    e.change_bp(1000);
    e.key(Key::Right);
    let start = gohan(&e).bp();
    for _ in 0..200 {
        e.held(1);
    }
    assert!(gohan(&e).bp() > start + 7_000, "{}", gohan(&e).bp());
    // A level change keeps the value at the cap too.
    e.change_bp(i64::from(BP_MAX));
    e.key(Key::Up);
    e.key(Key::Left);
    assert!(gohan(&e).bp() <= BP_MAX);
}

/// Down twice from the level row: the KI row.
fn on_gohan_ki() -> Editor {
    let mut e = on_gohan();
    e.key(Key::Down);
    e.key(Key::Down);
    assert_eq!(e.session().unwrap().row, Row::Ki);
    e
}

#[test]
fn the_ki_row_moves_max_ki_and_fills_ki_and_its_bonus_follows_the_level_up_and_down() {
    let mut e = on_gohan_ki(); // Gohan LV 20, max KI 40 = the table's
    for _ in 0..100 {
        e.key(Key::Right);
    }
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (140, 140));
    let g = e.labels().growth[1].clone();
    assert_eq!(ki_delta(&g, false, 20, gohan(&e).max_ki()), 100);
    e.key(Key::Up);
    e.key(Key::Up); // the level row
    for _ in 0..10 {
        e.key(Key::Right);
    }
    assert_eq!((gohan(&e).level(), gohan(&e).max_ki(), gohan(&e).ki()), (30, 160, 160));
    for _ in 0..5 {
        e.key(Key::Left);
    }
    assert_eq!((gohan(&e).level(), gohan(&e).max_ki()), (25, 150));
    // Y on the KI row: the table's value.
    e.key(Key::Down);
    e.key(Key::Down);
    e.key(Key::Y);
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (50, 50));
}

#[test]
fn the_ki_is_held_between_zero_and_999_with_its_lines() {
    let mut e = on_gohan_ki();
    e.change_ki(5000);
    assert_eq!(gohan(&e).max_ki(), KI_MAX);
    assert_eq!(e.notice(), Some("KI stops at 999."));
    e.change_ki(-5000);
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (0, 0));
    assert_eq!(e.notice(), Some("KI starts at 0."));
    // A held Right strides at most 100 a step and stops at 999.
    e.key(Key::Right);
    for _ in 0..400 {
        e.held(1);
    }
    assert_eq!(gohan(&e).max_ki(), KI_MAX);
    // A bonus at 999 does not carry the KI past 999 on a level change.
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::Right);
    assert_eq!(gohan(&e).level(), 21);
    assert!(gohan(&e).max_ki() <= KI_MAX, "{}", gohan(&e).max_ki());
}

#[test]
fn a_max_ki_already_past_the_cap_is_left_alone_by_right_and_lowered_by_left() {
    let mut sram = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = sram.slot(0).unwrap();
    let mut r = record(1, 20, 8050);
    r.set_max_ki(1500);
    r.set_ki(1500);
    slot.set_record(1, &r).unwrap();
    sram.set_slot(0, &slot).unwrap();
    let mut e = Editor::open(sram.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    e.key(Key::R);
    e.key(Key::Down);
    e.key(Key::Down);
    e.key(Key::Right);
    assert_eq!(gohan(&e).max_ki(), 1500);
    assert_eq!(e.notice(), Some("KI stops at 999."));
    e.key(Key::Left);
    assert_eq!(gohan(&e).max_ki(), 1499);
}

#[test]
fn a_member_without_a_level_table_edits_its_ki_plainly() {
    // Nail (id 8, no table) as `a_member_without_a_level_table_edits_the_bp_only` builds him (max KI 72 from `record`).
    let mut sram = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = sram.slot(0).unwrap();
    slot.set_record(8, &record(8, 36, 5000)).unwrap();
    slot.set_party(&[0, 8]).unwrap();
    sram.set_slot(0, &slot).unwrap();
    let mut e = Editor::open(sram.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    let nail = |e: &Editor| e.session().unwrap().members[1].record;
    e.key(Key::A);
    e.key(Key::R);
    e.key(Key::Down);
    e.key(Key::Down);
    e.key(Key::Right);
    assert_eq!((nail(&e).max_ki(), nail(&e).ki()), (73, 73));
    e.key(Key::Y);
    assert_eq!(e.notice(), Some("No table value for this level."));
    assert_eq!((nail(&e).max_ki(), nail(&e).ki()), (73, 73));
}

#[test]
fn with_the_pack_the_tables_ki_past_999_is_the_cap_and_the_bonus_does_not_pass_it() {
    let mut e = with_the_pack(999, &ModsSidecar::empty(), &cartridge());
    // Gohan (member 1) with a bonus of +100 at LV 20, then to LV 999: the KI is the table's (the bonus stops at it).
    e.key(Key::Down);
    e.key(Key::Down);
    e.change_ki(100);
    assert_eq!(gohan(&e).max_ki(), 140);
    e.key(Key::Up);
    e.key(Key::Up);
    e.change_level(979);
    let g = e.labels().growth[1].clone();
    let table = g.stats_at(999, true).unwrap().max_ki;
    assert!(table > KI_MAX, "{table}");
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (table, table));
    // Right on the KI row: refused with the table's value as the cap, and the value unchanged.
    e.key(Key::Down);
    e.key(Key::Down);
    e.key(Key::Right);
    assert_eq!(gohan(&e).max_ki(), table);
    let line = format!("KI stops at {table}.");
    assert_eq!(e.notice(), Some(line.as_str()));
}

/// An editor on Gohan's KI row, with Gohan's KI spent in the slot: 30 of a max KI of 40 (the table's).
fn on_gohan_ki_spent() -> Editor {
    let mut sram = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = sram.slot(0).unwrap();
    let mut r = record(1, 20, 8050);
    r.set_ki(30);
    slot.set_record(1, &r).unwrap();
    sram.set_slot(0, &slot).unwrap();
    let mut e = Editor::open(sram.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    e.key(Key::R);
    e.key(Key::Down);
    e.key(Key::Down);
    assert_eq!(e.session().unwrap().row, Row::Ki);
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (40, 30));
    e
}

#[test]
fn a_spent_ki_moved_up_and_back_is_the_record_the_slot_was_opened_with() {
    let mut e = on_gohan_ki_spent();
    e.key(Key::Right);
    e.key(Key::Left);
    let opened = e.session().unwrap().members[1].opened;
    assert_eq!(gohan(&e).0, opened.0, "byte for byte");
    assert!(!e.changed());
}

#[test]
fn a_spent_ki_is_filled_while_the_max_ki_is_not_back_at_the_opened_one() {
    let mut e = on_gohan_ki_spent();
    e.key(Key::Right);
    e.key(Key::Right);
    e.key(Key::Left);
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (41, 41));
}

#[test]
fn y_on_the_ki_row_back_at_the_opened_max_ki_gives_back_the_spent_ki() {
    // The table's value at LV 20 is 40, the max KI the slot was opened with.
    let mut e = on_gohan_ki_spent();
    e.key(Key::Right);
    e.key(Key::Y);
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (40, 30));
    assert!(!e.changed());
}

#[test]
fn after_a_level_change_the_opened_max_ki_comes_with_a_full_ki() {
    let mut e = on_gohan_ki_spent();
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::Right); // LV 21: max KI 42, filled
    assert_eq!((gohan(&e).level(), gohan(&e).max_ki(), gohan(&e).ki()), (21, 42, 42));
    e.key(Key::Down);
    e.key(Key::Down);
    e.key(Key::Left);
    e.key(Key::Left); // back at the opened max KI, but not at the opened level
    assert_eq!((gohan(&e).max_ki(), gohan(&e).ki()), (40, 40));
    assert!(e.changed());
}

#[test]
fn a_spent_ki_moved_up_and_back_leaves_with_nothing_changed_and_no_badge() {
    let mut e = on_gohan_ki_spent();
    e.key(Key::Right);
    e.key(Key::Left);
    e.key(Key::Start);
    assert_eq!((e.stage(), e.notice()), (Stage::Slots, Some("Nothing changed.")));
    assert!(e.take_commit().is_none(), "nothing written");
    assert!(matches!(e.cards()[0], Card::Game { cheats: false, .. }), "no CHEATS badge");
}

/// Down three times from the level row: the zeni row (the fixture's slot has 120).
fn on_zeni() -> Editor {
    let mut e = editor();
    e.key(Key::A);
    for _ in 0..3 {
        e.key(Key::Down);
    }
    assert_eq!(e.session().unwrap().row, Row::Zeni);
    e
}

#[test]
fn the_zeni_row_is_the_slots_and_is_held_between_zero_and_999() {
    let mut e = on_zeni();
    e.key(Key::Right);
    assert_eq!(e.session().unwrap().zeni, 121);
    e.key(Key::R); // another member: the same zeni
    assert_eq!(e.session().unwrap().zeni, 121);
    e.change_zeni(10_000);
    assert_eq!((e.session().unwrap().zeni, e.notice()), (999, Some("Zeni stops at 999.")));
    e.change_zeni(-10_000);
    assert_eq!((e.session().unwrap().zeni, e.notice()), (0, Some("Zeni starts at 0.")));
    e.key(Key::Right);
    for _ in 0..400 {
        e.held(1);
    }
    assert_eq!(e.session().unwrap().zeni, 999);
    e.key(Key::Y);
    assert_eq!(e.session().unwrap().zeni, 120, "Y: the value the slot was opened with");
}

#[test]
fn a_zeni_write_marks_the_slot_and_counts_as_a_change() {
    let mut e = on_zeni();
    e.change_zeni(879);
    assert_eq!(e.change_count(), 1);
    e.key(Key::Start);
    assert_eq!(e.stage(), Stage::Write(2));
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::A);
    let commit = e.take_commit().expect("a write");
    let slot = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    assert_eq!(slot.zeni(), 999);
    // The CHEATS badge, as `a_write_rekeys_every_sidecar_...` checks it: rekey, then `cheats.marked(0, new_checksum)`.
    let mut cheats = CheatSidecar::empty();
    commit.rekey(&mut Sidecars {
        bags: &mut Sidecar::empty(),
        cheats: &mut cheats,
        mods: &mut ModsSidecar::empty(),
        options: &mut SlotOptions::empty(),
    });
    assert!(cheats.marked(0, commit.new_checksum), "the badge");
}

#[test]
fn changing_ki_or_zeni_and_back_is_no_change() {
    let mut e = on_zeni();
    e.change_zeni(5);
    e.change_zeni(-5);
    e.key(Key::Up); // the KI row
    e.change_ki(7);
    e.change_ki(-7);
    assert!(!e.changed());
    assert_eq!(e.change_count(), 0);
    e.key(Key::Start);
    assert_eq!((e.stage(), e.notice()), (Stage::Slots, Some("Nothing changed.")));
}

#[test]
fn a_write_that_does_not_touch_ki_or_zeni_keeps_their_bytes() {
    // Open, change only Goku's level by one and a count in the bag, write.
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::Right); // Goku LV 11: max KI is the table's 22
    e.key(Key::R);
    e.key(Key::R); // All
    e.key(Key::Down);
    e.key(Key::Right); // one more of Obj2
    e.key(Key::Start);
    assert_eq!(e.stage(), Stage::Write(2));
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::A);
    let commit = e.take_commit().expect("a write");
    let (opened, written) = (
        SaveFile::from_bytes(&cartridge()).unwrap().slot(0).unwrap(),
        SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap(),
    );
    assert_eq!(written.zeni(), 120);
    assert_eq!(written.record(1).unwrap(), opened.record(1).unwrap(), "Gohan, byte for byte");
    let goku = written.record(0).unwrap();
    assert_eq!((goku.level(), goku.max_ki(), goku.ki()), (11, 22, 22));
}

#[test]
fn a_zeni_past_999_is_kept_by_a_write_that_does_not_touch_it() {
    // `Slot::set_zeni` refuses 1500, so the word is set through the page's bytes (ZENI = 0xB4 of the page, as `ssd_save`).
    let mut file = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = file.slot(0).unwrap();
    slot.set_page_byte(0xB4, 1500_u16.to_le_bytes()[0]);
    slot.set_page_byte(0xB5, 1500_u16.to_le_bytes()[1]);
    assert_eq!(slot.zeni(), 1500);
    file.set_slot(0, &slot).unwrap();
    let mut e = Editor::open(file.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    for _ in 0..3 {
        e.key(Key::Down);
    }
    e.key(Key::Right);
    assert_eq!((e.session().unwrap().zeni, e.notice()), (1500, Some("Zeni stops at 999.")));
    assert!(!e.changed(), "a refused Right changes nothing");
    // A level change and a write succeed and the written slot still reads 1500.
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::Right);
    e.key(Key::Start);
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::A);
    let commit = e.take_commit().expect("a write");
    let written = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    assert_eq!((written.zeni(), written.record(0).unwrap().level()), (1500, 11));
    // Left from past the cap goes to the cap (999).
    let mut e = Editor::open(file.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    for _ in 0..3 {
        e.key(Key::Down);
    }
    e.key(Key::Left);
    assert_eq!(
        (e.session().unwrap().zeni, e.notice()),
        (ZENI_MAX, Some("Zeni stops at 999.")),
        "Left on a zeni past the cap goes to the cap"
    );
}

#[test]
fn left_on_a_zeni_past_999_goes_to_999_and_the_write_keeps_the_other_edits() {
    // A slot whose zeni is 1500 (set through the page's bytes, as above): Gohan's level up by one, then Left on the zeni row.
    let mut file = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = file.slot(0).unwrap();
    slot.set_page_byte(0xB4, 1500_u16.to_le_bytes()[0]);
    slot.set_page_byte(0xB5, 1500_u16.to_le_bytes()[1]);
    file.set_slot(0, &slot).unwrap();
    let mut e = Editor::open(file.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    e.key(Key::R); // Gohan
    e.key(Key::Right); // LV 21
    for _ in 0..3 {
        e.key(Key::Down);
    }
    e.key(Key::Left);
    assert_eq!((e.session().unwrap().zeni, e.notice()), (999, Some("Zeni stops at 999.")));
    e.key(Key::Start);
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::A);
    let commit = e.take_commit().expect("a write");
    let written = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    assert_eq!((written.zeni(), written.record(1).unwrap().level()), (999, 21));
}

#[test]
fn the_rows_stop_at_the_level_row_and_the_zeni_row_and_a_held_key_strides_at_most_100_on_ki_and_zeni()
 {
    // Krillin has no forms: Up stops at the level row.
    let mut k =
        Editor::open(&cartridge_with(3, 8, 500), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    k.key(Key::A);
    k.key(Key::R);
    assert_eq!(k.session().unwrap().members[1].id, 3);
    k.key(Key::Up);
    assert_eq!(k.session().unwrap().row, Row::Level, "Up stops at the level row");
    // Goku has forms: Up goes to the form row and stops there.
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form, "Up stops at the first row");
    e.key(Key::Down);
    assert_eq!(e.session().unwrap().row, Row::Level);
    for row in [Row::Bp, Row::Ki, Row::Zeni, Row::Zeni] {
        e.key(Key::Down);
        assert_eq!(e.session().unwrap().row, row, "Down walks the rows and stops at the last");
    }
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Ki);
    // The strongest hold (x1000) steps a KI by 100 (Goku's max KI is the table's 20) ...
    e.step(1, 1000);
    assert_eq!(e.session().unwrap().members[0].record.max_ki(), 120);
    e.step(-1, 1000);
    assert_eq!(e.session().unwrap().members[0].record.max_ki(), 20);
    // ... and the zeni by 100 (the slot has 120).
    e.key(Key::Down);
    e.step(1, 1000);
    assert_eq!(e.session().unwrap().zeni, 220);
    e.step(-1, 1000);
    assert_eq!(e.session().unwrap().zeni, 120);
}

fn on_bag() -> Editor {
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::L); // Party, first member: L goes to the last page (Tools)
    e
}

#[test]
fn the_pages_are_walked_with_l_and_r_through_the_members_and_the_tabs() {
    let mut e = editor();
    e.key(Key::A);
    assert_eq!(e.session().unwrap().page, Page::Party);
    e.key(Key::R);
    assert_eq!(e.session().unwrap().member, 1);
    e.key(Key::R);
    assert_eq!(e.session().unwrap().page, Page::All);
    e.key(Key::R);
    e.key(Key::R);
    assert_eq!(e.session().unwrap().page, Page::Tools);
    e.key(Key::R);
    assert_eq!((e.session().unwrap().page, e.session().unwrap().member), (Page::Party, 0));
    e.key(Key::L);
    assert_eq!(e.session().unwrap().page, Page::Tools);
    e.key(Key::L);
    e.key(Key::L);
    e.key(Key::L);
    assert_eq!((e.session().unwrap().page, e.session().unwrap().member), (Page::Party, 1));
}

#[test]
fn the_count_stepper_removes_at_zero_stops_at_ninety_nine_and_leaves_key_items_alone() {
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::R);
    e.key(Key::R); // All
    // Stacks in bag order: the key items first (Dragon Ball 33), then Obj2 x2, Obj4, Obj15.
    let all = e.stacks(Page::All);
    assert_eq!(
        all.iter().map(|s| (s.object, s.count)).collect::<Vec<_>>(),
        [(33, 1), (2, 2), (4, 1), (15, 1)]
    );
    // Cursor on the Dragon Ball: one at a time.
    e.key(Key::Right);
    assert_eq!(e.notice(), Some("\"Obj33\": one at a time."));
    e.key(Key::Down);
    for _ in 0..200 {
        e.key(Key::Right);
    }
    assert_eq!(e.stacks(Page::All)[1].count, 99);
    assert_eq!(e.notice(), Some("Obj2: 99 is the most a stack holds."));
    for _ in 0..98 {
        e.key(Key::Left);
    }
    assert_eq!(e.stacks(Page::All)[1].count, 1);
    e.key(Key::Left);
    assert_eq!(e.stacks(Page::All).len(), 3, "0 removes the stack");
}

#[test]
fn y_removes_a_stack_without_a_question_but_a_story_stack_asks_with_the_cursor_on_cancel() {
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::R);
    e.key(Key::R);
    e.key(Key::Down); // Obj2
    e.key(Key::Y);
    assert_eq!(e.stage(), Stage::Edit);
    assert!(e.stacks(Page::All).iter().all(|s| s.object != 2));
    e.key(Key::Up); // the Dragon Ball
    e.key(Key::Y);
    assert!(matches!(e.stage(), Stage::Ask(Ask::Remove { .. }, 1)), "the cursor starts on Cancel");
    e.key(Key::A);
    assert_eq!(e.stage(), Stage::Edit);
    assert!(e.stacks(Page::All).iter().any(|s| s.object == 33), "Cancel keeps it");
    e.key(Key::Y);
    e.key(Key::Left);
    e.key(Key::A);
    assert!(e.stacks(Page::All).iter().all(|s| s.object != 33), "Remove anyway takes it");
}

#[test]
fn the_picker_adds_units_to_the_stack_and_asks_before_a_story_object() {
    let mut e = on_bag();
    e.key(Key::X);
    assert_eq!(e.stage(), Stage::Add);
    // Pick Obj2 (id 2): R twice from 0, three units.
    e.key(Key::R);
    e.key(Key::R);
    for _ in 0..2 {
        e.key(Key::Right);
    }
    e.key(Key::A);
    assert_eq!(e.session().unwrap().bag.units_of(2), 5, "2 + 3 join the stack");
    assert_eq!(e.stage(), Stage::Add, "the picker stays");
    // Y back to 1.
    e.key(Key::Y);
    assert_eq!(e.session().unwrap().how_many, 1);
    // A story object (26, Gohan): a question, Cancel by default.
    for _ in 0..24 {
        e.key(Key::R);
    }
    assert_eq!(e.session().unwrap().pick, 26);
    e.key(Key::A);
    assert!(matches!(e.stage(), Stage::Ask(Ask::Add { object: 26, count: 1 }, 1)));
    e.key(Key::A);
    assert_eq!(e.session().unwrap().bag.units_of(26), 0, "Cancel adds nothing");
    e.key(Key::A);
    e.key(Key::Left);
    e.key(Key::A);
    assert_eq!(e.session().unwrap().bag.units_of(26), 1);
    // A key item already held is one at a time; the Moon (20) is a story object too.
    for _ in 0..7 {
        e.key(Key::R);
    }
    assert_eq!(e.session().unwrap().pick, 33);
    e.key(Key::A);
    assert_eq!(e.notice(), Some("\"Obj33\": one at a time."));
    assert!(story(e.labels(), 20) && story(e.labels(), 23) && !story(e.labels(), 2));
}

#[test]
fn a_bag_of_sixty_stacks_refuses_a_new_object_but_still_stacks_the_ones_it_has() {
    let mut e = on_bag();
    {
        let session = e.session.as_mut().unwrap();
        session.bag = Bag::new(Rules { slots: 2, stack: 99 });
        session.bag.add(2, 0, Class::of(2, false)).unwrap();
        session.bag.add(4, 0, Class::of(4, false)).unwrap();
        session.pick = 6;
    }
    e.stage = Stage::Add;
    e.key(Key::A);
    assert_eq!(e.notice(), Some("Bag full: no slot left for a new object."));
    assert_eq!(e.session().unwrap().bag.units_of(6), 0);
    e.session.as_mut().unwrap().pick = 4;
    e.key(Key::A);
    assert_eq!(e.session().unwrap().bag.units_of(4), 2);
}

#[test]
fn finishing_with_no_change_leaves_with_a_line_and_with_a_change_asks_with_the_cursor_on_keep_editing()
 {
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::Start);
    assert_eq!((e.stage(), e.notice()), (Stage::Slots, Some("Nothing changed.")));
    e.key(Key::A);
    e.key(Key::B);
    assert_eq!(e.stage(), Stage::Slots, "B with nothing changed just leaves");
    e.key(Key::A);
    e.key(Key::Right);
    assert!(e.changed());
    e.key(Key::B);
    assert_eq!(e.stage(), Stage::Write(2), "Keep editing is the first choice");
    e.key(Key::A);
    assert_eq!(e.stage(), Stage::Edit);
    e.key(Key::Start);
    e.key(Key::Up);
    e.key(Key::A);
    assert_eq!(e.stage(), Stage::Slots);
    assert!(e.take_commit().is_none(), "Write was not chosen");
    e.key(Key::A);
    assert!(!e.changed(), "Discard dropped the edit");
}

#[test]
fn writing_the_slot_projects_the_bag_with_attributes_state_words_count_and_a_good_checksum() {
    let mut e = on_gohan();
    for _ in 0..10 {
        e.key(Key::Right);
    }
    e.key(Key::Down);
    for _ in 0..3000 {
        e.key(Key::Right);
    }
    // Bag: remove the Dragon Ball? No: add 2 of Obj6 and one Obj8.
    e.key(Key::R);
    e.key(Key::X);
    for _ in 0..6 {
        e.key(Key::R);
    }
    e.key(Key::Right);
    e.key(Key::A);
    e.key(Key::Y);
    e.key(Key::R);
    e.key(Key::R);
    e.key(Key::A);
    e.key(Key::B);
    e.key(Key::Start);
    assert_eq!(e.stage(), Stage::Write(2));
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::A);
    let commit = e.take_commit().expect("a write");
    assert_eq!((commit.slot, commit.edited.clone()), (0, vec![(Some(1), 1)]));
    let file = SaveFile::from_bytes(&commit.sram).unwrap();
    assert_eq!(file.status(0), Ok(SlotStatus::Good));
    let slot = file.slot(0).unwrap();
    let g = slot.record(1).unwrap();
    assert_eq!((g.level(), g.bp(), g.exp(), g.max_hp()), (30, 16409 + 3000, 9000, 300));
    assert_eq!(slot.record(0).unwrap().bp(), 1000, "an unchanged member is untouched");
    let items = slot.items();
    assert_eq!(slot.page()[0xB2], items.len() as u8);
    assert_eq!(
        items.iter().map(|i| i.id).collect::<Vec<_>>(),
        [33, 2, 4, 15, 6, 8],
        "key items first, then in order"
    );
    assert_eq!(items[0].attr, 0xC8, "the ROM attribute without its low bit");
    assert_eq!(slot.item_words()[3], 0x9600, "Porunga's state word follows its entry");
    assert_eq!(slot.page()[0xB3], 6, "the rows of the first page");
    assert_eq!(slot.zeni(), 120);
    // The backup copy is the same.
    let b = SLOT_BASES[0];
    assert_eq!(
        commit.sram[b..b + ssd_save::SLOT_LEN],
        commit.sram[b + ssd_save::BACKUP_OFFSET..b + ssd_save::BACKUP_OFFSET + ssd_save::SLOT_LEN]
    );
    assert_ne!(commit.old_checksum, commit.new_checksum);
    assert_eq!(commit.new_checksum, checksum_word(&commit.sram, 0));
    assert_eq!(commit.bag.units_of(6), 2);
    // The picker shows the new slot with the CHEATS badge and "Slot 01 written."
    assert_eq!(e.stage(), Stage::Slots);
    assert_eq!(e.written(), Some(0));
    assert!(matches!(e.cards()[0], Card::Game { cheats: true, .. }));
}

#[test]
fn at_most_twenty_one_entries_are_projected_and_twenty_four_when_the_bag_is_full() {
    let mut e = editor();
    e.key(Key::A);
    {
        let session = e.session.as_mut().unwrap();
        session.bag = Bag::new(Rules { slots: 30, stack: 99 });
        for object in 0..30 {
            session.bag.add(object, 0, Class::of(object, false)).unwrap();
        }
        // Make the bag count as changed.
        session.members[0].record.set_bp(1);
    }
    e.stage = Stage::Write(0);
    e.key(Key::A);
    let commit = e.take_commit().unwrap();
    let slot = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    assert_eq!(slot.items().len(), 24, "a full bag shows the original's 24");
    assert_eq!(commit.bag.stacks().len(), 30);
}

#[test]
fn a_write_rekeys_every_sidecar_to_the_new_checksum_and_drops_the_wide_bp_of_the_edited_members() {
    let mut e = on_gohan();
    e.key(Key::Right);
    e.stage = Stage::Write(0);
    e.key(Key::A);
    let commit = e.take_commit().unwrap();
    let (old, new) = (commit.old_checksum, commit.new_checksum);
    let mut bags = Sidecar::empty();
    let mut cheats = CheatSidecar::empty();
    cheats.store(0, old, Cheats::default());
    let mut mods = ModsSidecar::empty();
    let mut high = vec![0_u8; HIGH_BYTES];
    high[2] = 5; // party position 1 (Gohan)
    high[0x20 + 2] = 5; // snapshot of character 1
    high[0] = 7; // party position 0 stays
    mods.store(
        0,
        old,
        ModState {
            flags: Some(vec![1; crate::mods_state::FLAG_BYTES]),
            high: Some(high),
            levels: None,
        },
    );
    let mut options = SlotOptions::empty();
    let mut values = Values::new();
    values.set("difficulty.preset", 2);
    options.store(0, old, values.clone());
    // Another slot is not touched.
    options.store(2, 9, values.clone());
    commit.rekey(&mut Sidecars {
        bags: &mut bags,
        cheats: &mut cheats,
        mods: &mut mods,
        options: &mut options,
    });
    assert_eq!(bags.bag_for(0, new).map(Bag::units), Some(5));
    assert!(bags.bag_for(0, old).is_none());
    assert!(cheats.entry_for(0, old).is_none() && cheats.marked(0, new), "the badge");
    assert_eq!(options.entry_for(0, new), Some(&values));
    assert!(options.entry_for(0, old).is_none());
    assert_eq!(options.entry_for(2, 9), Some(&values));
    let state = mods.entry_for(0, new).unwrap();
    let high = state.high.as_ref().unwrap();
    assert_eq!(
        (high[0], high[2], high[0x22]),
        (7, 0, 0),
        "Gohan's high parts are gone, Goku's stay"
    );
    assert!(state.flags.is_some(), "the extended flags follow the slot");
    // A slot with no entries gets a bag and the badge, nothing else.
    let (mut bags, mut cheats, mut mods, mut options) =
        (Sidecar::empty(), CheatSidecar::empty(), ModsSidecar::empty(), SlotOptions::empty());
    commit.rekey(&mut Sidecars {
        bags: &mut bags,
        cheats: &mut cheats,
        mods: &mut mods,
        options: &mut options,
    });
    assert!(bags.bag_for(0, new).is_some() && cheats.marked(0, new));
    assert!(mods.entry_for(0, new).is_none() && options.entry_for(0, new).is_none());
}

#[test]
fn a_slot_that_changed_under_the_editor_is_not_written_over() {
    let mut e = on_gohan();
    e.key(Key::Right);
    let mut other = cartridge();
    other[SLOT_BASES[0] + 0x10] ^= 1;
    e.observe(&other);
    assert_eq!(e.stage(), Stage::Slots);
    assert_eq!(e.notice(), Some("Slot 01 changed. Open it again."));
    assert!(e.session().is_none());
}

#[test]
fn the_saved_bag_of_a_slot_is_the_one_the_editor_edits() {
    let sram = cartridge();
    let checksum = checksum_word(&sram, 0);
    let mut bag = Bag::new(Rules::default());
    bag.add(2, 0, Class::of(2, false)).unwrap();
    for _ in 0..40 {
        bag.add(7, 0, Class::of(7, false)).unwrap();
    }
    let mut sidecar = Sidecar::empty();
    sidecar.store(0, checksum, &bag);
    let mut e = Editor::open(&sram, &labels(), &sidecar, [false; 3]).unwrap();
    let Card::Game { summary, .. } = &e.cards()[0] else { panic!() };
    assert_eq!(summary.items, 41, "the units of the bag");
    e.key(Key::A);
    assert_eq!(e.session().unwrap().bag.units_of(7), 40);
    // A sidecar for another checksum is not the slot's: the bag is rebuilt from the list.
    let mut stale = Sidecar::empty();
    stale.store(0, checksum ^ 1, &bag);
    let mut e = Editor::open(&sram, &labels(), &stale, [false; 3]).unwrap();
    e.key(Key::A);
    assert_eq!(e.session().unwrap().bag.units_of(7), 0);
    assert_eq!(e.session().unwrap().bag.units_of(2), 2);
}

#[test]
fn every_screen_draws_inside_the_space_with_the_texts_of_the_design() {
    let mut e = editor();
    let texts =
        |e: &Editor| -> Vec<String> { scene(e).texts().map(|(_, _, t)| t.to_owned()).collect() };
    assert!(texts(&e).contains(&"Edit saves".to_owned()));
    e.key(Key::A);
    let party = texts(&e);
    assert!(
        party.iter().any(|t| t == "Slot 01") && party.iter().any(|t| t.starts_with("Left Right"))
    );
    e.key(Key::R);
    e.key(Key::Right);
    e.key(Key::Down);
    e.key(Key::Right);
    let party = texts(&e);
    assert!(party.iter().any(|t| t.contains("over the game's")), "{party:?}");
    for _ in 0..2 {
        e.key(Key::R);
    }
    assert!(texts(&e).iter().any(|t| t == "Bag"));
    e.key(Key::X);
    assert!(texts(&e).iter().any(|t| t == "-- Add object --"));
    e.key(Key::B);
    e.key(Key::Start);
    let sheet = texts(&e);
    assert!(sheet.iter().any(|t| t.starts_with("Write the changes to slot 01")), "{sheet:?}");
    assert!(sheet.iter().any(|t| t == "Keep editing"));
    // Nothing leaves the 1280 x 720 space.
    for op in scene(&e).ops() {
        if let Op::Text { x, y, .. } = op {
            assert!((0.0..=WIDTH).contains(x) && (0.0..=HEIGHT).contains(y), "{x} {y}");
        }
    }
    assert_eq!(title_strip().texts().count(), 2);
}

/// The horizontal extent of each text run: (left, right, y, text).
fn extents(list: &DrawList) -> Vec<(f32, f32, f32, String)> {
    list.ops()
        .iter()
        .filter_map(|op| match op {
            Op::Text { x, y, text, size, align, .. } => {
                let width = crate::layout::text_width(text, *size);
                let left = match align {
                    Align::Left => *x,
                    Align::Right => x - width,
                    Align::Centre => x - width / 2.0,
                };
                Some((left, left + width, *y, text.clone()))
            }
            _ => None,
        })
        .collect()
}

/// No two runs of one line touch each other (the old value, the arrow and the new value of a row were one blur).
fn assert_no_collision(list: &DrawList) {
    let runs = extents(list);
    for (n, a) in runs.iter().enumerate() {
        for b in &runs[n + 1..] {
            if (a.2 - b.2).abs() < 1.0 {
                assert!(a.1 + 2.0 <= b.0 || b.1 + 2.0 <= a.0, "{a:?} runs into {b:?}");
            }
        }
    }
}

#[test]
fn the_old_value_the_arrow_and_the_new_value_of_a_row_keep_their_own_columns() {
    // Six digits of the new value (`FOLLOWS_TEXT`, 26 px; checked here at 28 px, the wider) and of the old one (16 px)
    // still sit apart, whatever the figures.
    use crate::layout::text_width;
    let old_left = super::draw::OLD_RIGHT - text_width("999999", SMALL_TEXT);
    assert!(old_left > super::draw::RIGHT_WINDOW.x, "{old_left}");
    let (old_right, arrow_left) = (super::draw::OLD_RIGHT, super::draw::ARROW_LEFT);
    assert!(old_right + 8.0 <= arrow_left);
    assert!(
        super::draw::ARROW_LEFT + text_width(">", SMALL_TEXT) + 8.0
            <= super::draw::NEW_RIGHT - text_width("999999", 28.0)
    );
    // And a member whose level, HP, KI, EXP and next-level figures all change draws no run into another.
    let mut e = on_gohan();
    e.key(Key::Right);
    e.key(Key::Right);
    assert_no_collision(&scene(&e));
}

#[test]
fn the_write_sheet_and_the_story_question_keep_their_lines_in_their_windows() {
    let mut e = on_bag();
    e.key(Key::X);
    for _ in 0..3 {
        e.key(Key::R);
    }
    e.key(Key::A);
    e.key(Key::B);
    e.key(Key::Start);
    // The runs painted after the window itself (what lies under it is the editor's page).
    let inside = |list: &DrawList, window: Rect, what: &str| {
        let from = list
            .ops()
            .iter()
            .position(|op| matches!(op, Op::Window { rect } if *rect == window))
            .expect(what);
        let mut above = DrawList::new();
        // Up to the next window (the foot of the picker comes after the question).
        for op in list.ops()[from..]
            .iter()
            .enumerate()
            .take_while(|(n, op)| *n == 0 || !matches!(op, Op::Window { .. }))
            .map(|(_, op)| op)
        {
            above.push(op.clone());
        }
        for (left, right, _, text) in extents(&above) {
            assert!(
                left >= window.x && right <= window.right() - 8.0,
                "{what}: {text:?} {left} {right}"
            );
        }
    };
    assert!(matches!(e.stage(), Stage::Write(_)), "{:?}", e.stage());
    inside(&scene(&e), Rect::new(320.0, 150.0, 640.0, 400.0), "write sheet");
    // The question of the picker (26 is the story object of the fixture).
    let mut e = on_bag();
    e.key(Key::X);
    for _ in 0..26 {
        e.key(Key::R);
    }
    e.key(Key::A);
    assert!(matches!(e.stage(), Stage::Ask(..)));
    let list = scene(&e);
    inside(&list, Rect::new(760.0, 438.0, 480.0, 170.0), "story question");
    assert!(extents(&list).iter().any(|(_, _, _, text)| text == "! STORY ITEM"));
    assert!(list.texts().any(|(_, _, t)| t.contains("Add anyway or Cancel")));
}

/// An editor on slot 0 with the pack's level cap and the mod state `mods`, on Gohan (the character with the 48-level table).
fn with_the_pack(cap: u16, mods: &ModsSidecar, sram: &[u8]) -> Editor {
    let mut e = Editor::open(sram, &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.set_progression(Some(cap), mods);
    e.key(Key::A);
    e.key(Key::R);
    assert_eq!(e.session().unwrap().members[e.session().unwrap().member].id, 1);
    e
}

fn rekeyed(commit: &Commit, mods: &mut ModsSidecar) {
    commit.rekey(&mut Sidecars {
        bags: &mut Sidecar::empty(),
        cheats: &mut CheatSidecar::empty(),
        mods,
        options: &mut SlotOptions::empty(),
    });
}

#[test]
fn without_the_pack_a_level_past_the_games_cap_is_refused_and_the_state_is_untouched() {
    let mut e = on_gohan();
    e.change_level(100);
    assert_eq!(e.session().unwrap().members[1].level(), 48, "the game's cap");
    e.change_level(1);
    assert_eq!(e.notice(), Some("Gohan stops at LV 48."));
    assert_eq!(e.bp_max(), u64::from(BP_MAX));
    // A level cap of the game's own (48) is no pack with the parameter, and a held key does not stride the levels.
    let mut also = Editor::open(&cartridge(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    also.set_progression(Some(48), &ModsSidecar::empty());
    assert_eq!(also.level_cap(), None);
    also.key(Key::A);
    also.key(Key::R);
    also.step(1, 100);
    assert_eq!(
        also.session().unwrap().members[1].level(),
        21,
        "one level a press, whatever the scale"
    );
    // A write leaves the mod state alone.
    e.stage = Stage::Write(0);
    e.key(Key::A);
    let commit = e.take_commit().unwrap();
    assert_eq!(commit.wide.len(), 0);
    let mut mods = ModsSidecar::empty();
    rekeyed(&commit, &mut mods);
    assert!(mods.entry_for(0, commit.new_checksum).is_none());
}

#[test]
fn with_the_pack_a_level_up_to_its_cap_is_set_on_the_games_curves_and_written_to_the_mod_state() {
    let sram = cartridge();
    let mut e = with_the_pack(999, &ModsSidecar::empty(), &sram);
    assert_eq!(e.bp_max(), BP_MAX_WIDE);
    // The owner's delta: +3000 at level 20 (the game's own BP, 8050).
    e.key(Key::Down);
    for _ in 0..3000 {
        e.key(Key::Right);
    }
    e.key(Key::Up);
    e.change_level(979);
    let growth = e.labels().growth[1].clone();
    let point = growth.anchor().unwrap().at(999);
    let member = e.session().unwrap().members[1].clone();
    assert_eq!((member.level(), member.record.level(), member.wide.level), (999, 99, 999));
    assert_eq!(member.bp(), point.bp + 3000, "BP = curve(level) + delta");
    assert!(member.bp() > 1 << 24, "a wide BP: its high part is in the mod state");
    assert_eq!(member.wide.bp_high, (member.bp() >> 24) as u16);
    assert_eq!(member.exp(), point.exp, "the EXP the level begins at, with its high byte");
    assert_eq!(member.wide.exp_high, (point.exp >> 24) as u8);
    assert_eq!(
        (member.record.max_hp(), member.record.max_ki(), member.record.hp()),
        (point.max_hp, point.ki as u16, point.max_hp)
    );
    // Down a level and up again: the delta is kept.
    e.change_level(-1);
    assert_eq!(e.session().unwrap().members[1].bp(), growth.anchor().unwrap().at(998).bp + 3000);
    e.change_level(1);
    // The cap holds, and says so.
    e.change_level(1);
    assert_eq!(e.notice(), Some("Gohan stops at LV 999."));
    // Write: the record, then the state re-keyed to the new checksum word.
    e.stage = Stage::Write(0);
    e.key(Key::A);
    let commit = e.take_commit().unwrap();
    let written = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap().record(1).unwrap();
    assert_eq!((written.level(), u64::from(written.bp())), (99, member.bp() & 0xFF_FFFF));
    assert_eq!(u64::from(written.exp()), member.exp() & 0xFF_FFFF);
    let mut mods = ModsSidecar::empty();
    rekeyed(&commit, &mut mods);
    assert!(mods.entry_for(0, commit.old_checksum).is_none());
    let state = mods.entry_for(0, commit.new_checksum).expect("the state follows the slot");
    let levels = state.levels.as_ref().unwrap();
    assert_eq!(u16::from_le_bytes([levels[2], levels[3]]), 999, "Gohan's wide level");
    assert_eq!(levels[24 + 1], member.wide.exp_high);
    let high = state.high.as_ref().unwrap();
    assert_eq!(u16::from_le_bytes([high[2], high[3]]), member.wide.bp_high, "party position 1");
    // Opened again, the slot reads back as it was written, in the picker too.
    let mut again = Editor::open(&commit.sram, &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    again.set_progression(Some(999), &mods);
    again.key(Key::A);
    again.key(Key::R);
    let back = again.session().unwrap().members[1].clone();
    assert_eq!((back.level(), back.bp(), back.exp()), (999, member.bp(), member.exp()));
    assert!(!back.changed());
    // And a second member edited later keeps Gohan's part of the state.
    again.key(Key::L);
    again.change_level(190);
    again.stage = Stage::Write(0);
    again.key(Key::A);
    let second = again.take_commit().unwrap();
    rekeyed(&second, &mut mods);
    let state = mods.entry_for(0, second.new_checksum).unwrap();
    let levels = state.levels.as_ref().unwrap();
    assert_eq!(u16::from_le_bytes([levels[0], levels[1]]), 200, "Goku's");
    assert_eq!(u16::from_le_bytes([levels[2], levels[3]]), 999, "Gohan's is kept");
}

#[test]
fn a_level_inside_the_games_table_clears_the_wide_level_and_a_pack_cap_below_999_is_the_limit() {
    let mut e = with_the_pack(150, &ModsSidecar::empty(), &cartridge());
    e.change_level(500);
    assert_eq!(e.session().unwrap().members[1].level(), 150, "clamped to the pack's cap");
    assert_eq!(e.notice(), Some("Gohan stops at LV 150."));
    e.change_level(-110);
    let member = e.session().unwrap().members[1].clone();
    assert_eq!((member.level(), member.record.level(), member.wide.level), (40, 40, 0));
    assert_eq!((member.wide.exp_high, member.wide.bp_high), (0, 0));
    // A held key strides the levels with the pack: 100 at the longest.
    e.step(1, 1000);
    assert_eq!(e.session().unwrap().members[1].level(), 140);
    // The wide level counts only while the record's byte agrees with it.
    let mut record = record(1, 99, 5);
    assert_eq!(level_of(&record, &Wide { level: 150, ..Wide::default() }), 150);
    record.set_level(60);
    assert_eq!(level_of(&record, &Wide { level: 150, ..Wide::default() }), 60);
}

#[test]
fn the_levels_of_a_character_the_pack_does_not_extend_stay_at_the_games_cap() {
    let e = with_the_pack(999, &ModsSidecar::empty(), &cartridge());
    assert!(e.extended(1) && !e.extended(8) && !e.extended(11), "Nail and Dende are not extended");
    assert_eq!(e.cap_of(11), 3);
    assert_eq!(e.cap_of(1), 999);
}

#[test]
fn the_editor_draws_three_digit_levels_and_a_ten_digit_bp_inside_its_windows() {
    let mut e = with_the_pack(999, &ModsSidecar::empty(), &cartridge());
    e.change_level(979);
    e.change_bp(1_700_000_000);
    let bp = e.session().unwrap().members[1].bp();
    assert!(bp > 1_000_000_000, "{bp}");
    let list = scene(&e);
    assert!(list.texts().any(|(_, _, t)| t == "LV 999"), "the list row");
    assert!(list.texts().any(|(_, _, t)| t == format!("BP {bp}")));
    for (left, right, _, text) in extents(&list) {
        assert!(left >= 0.0 && right <= WIDTH, "{text:?} {left} {right}");
    }
    assert_no_collision(&list);
}

/// The width a run may take on screen, estimated on the safe side: a CJK or full-width character (the translations' words,
/// `隊伍：`, `ＬＶ`, `（ＢＰ`) takes a whole em, anything else the layout's advance. The real font's widths are seen on screen
/// only.
fn drawn_width(text: &str, size: f32) -> f32 {
    text.chars().map(|c| if c >= '\u{2E80}' { size } else { crate::layout::ADVANCE * size }).sum()
}

/// The extent of each text run: (left, right, top, bottom, text); y is the run's middle (the editor passes the middle of a row
/// or window), so the run spans its size around it. Widths are [`drawn_width`]'s (the layout's own for English).
fn boxes(list: &DrawList) -> Vec<(f32, f32, f32, f32, String)> {
    list.ops()
        .iter()
        .filter_map(|op| match op {
            Op::Text { x, y, text, size, align, .. } => {
                let width = drawn_width(text, *size);
                let left = match align {
                    Align::Left => *x,
                    Align::Right => x - width,
                    Align::Centre => x - width / 2.0,
                };
                Some((left, left + width, y - size / 2.0, y + size / 2.0, text.clone()))
            }
            _ => None,
        })
        .collect()
}

/// The ops of `list` from the write sheet's window on (what lies under it is the editor's page), with `table` applied.
fn the_sheet(list: &DrawList, table: Option<&crate::ui_text::UiText>) -> DrawList {
    let window = Rect::new(320.0, 150.0, 640.0, 400.0);
    let from = list
        .ops()
        .iter()
        .position(|op| matches!(op, Op::Window { rect } if *rect == window))
        .expect("the sheet");
    let mut sheet = DrawList::new();
    for op in &list.ops()[from..] {
        sheet.push(op.clone());
    }
    if let Some(table) = table {
        sheet.map_text(|text| table.get(text));
    }
    sheet
}

/// Every run of the write sheet lies inside it (8 px off its right edge, as the `inside` check of
/// `the_write_sheet_and_the_story_question_keep_their_lines_in_their_windows`), no two runs overlap, and each summary line
/// (18 px) is at most the sheet's 564 px of text.
fn assert_sheet_clear(sheet: &DrawList) {
    let window = Rect::new(320.0, 150.0, 640.0, 400.0);
    let runs = boxes(sheet);
    for b in &runs {
        assert!(
            b.0 >= window.x
                && b.1 <= window.right() - 8.0
                && b.2 >= window.y
                && b.3 <= window.bottom(),
            "{b:?} leaves the sheet"
        );
    }
    for (n, a) in runs.iter().enumerate() {
        for b in &runs[n + 1..] {
            let apart = a.1 + 2.0 <= b.0 || b.1 + 2.0 <= a.0 || a.3 <= b.2 || b.3 <= a.2;
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
    for op in sheet.ops() {
        if let Op::Text { text, size, .. } = op
            && (*size - 18.0).abs() < 0.01
        {
            assert!(drawn_width(text, *size) <= 564.0, "{text:?} is {}", drawn_width(text, *size));
        }
    }
}

/// A cartridge as [`cartridge`], with character `id` (LV `level`, `bp`) in the second place of the party instead of Gohan.
fn cartridge_with(id: u8, level: u8, bp: u32) -> Vec<u8> {
    let mut file = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = file.slot(0).unwrap();
    slot.set_record(id, &record(id, level, bp)).unwrap();
    slot.set_party(&[0, id]).unwrap();
    file.set_slot(0, &slot).unwrap();
    file.as_bytes().to_vec()
}

// ---- Members who are not in the party ----

/// A cartridge whose slot 0 has Goku alone in the party, Krillin (LV 8) who joined and waits outside it (his flags cleared, as the
/// game does while Piccolo is back), and in Tien's place of the roster what the memory held at power-on (a character byte that is not
/// his, a level of 200).
fn cartridge_with_a_bench() -> Vec<u8> {
    let mut file = SaveFile::blank();
    let mut slot = Slot::empty();
    slot.set_record(0, &record(0, 10, 1000)).unwrap();
    let mut krillin = record(3, 8, 500);
    krillin.set_flags(0);
    krillin.set_max_hp(80);
    krillin.set_hp(80);
    slot.set_record(3, &krillin).unwrap();
    let mut noise = Record::blank();
    noise.set_character_id(0x77);
    noise.set_level(200);
    noise.set_max_hp(0x5555);
    slot.set_record(4, &noise).unwrap();
    slot.set_party(&[0]).unwrap();
    file.set_slot(0, &slot).unwrap();
    file.as_bytes().to_vec()
}

/// The worst party line: the longest name of the fixture (Chiaotzu, 8 letters), with the pack, LV 20 > 999, BP 8050 >
/// 9999999999 and max KI 40 > 9999 (set on the record: the editor's own cap is lower).
fn on_the_widest_line() -> Editor {
    let mut e =
        Editor::open(&cartridge_with(6, 20, 8050), &labels(), &Sidecar::empty(), [false; 3])
            .unwrap();
    e.set_progression(Some(999), &ModsSidecar::empty());
    e.key(Key::A);
    e.key(Key::R);
    assert_eq!(e.session().unwrap().members[1].name, "Chiaotzu");
    e.change_level(979);
    e.change_bp(20_000_000_000);
    let session = e.session.as_mut().unwrap();
    session.members[1].record.set_max_ki(9999);
    e
}

fn with_a_bench() -> Editor {
    let mut e =
        Editor::open(&cartridge_with_a_bench(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    e
}

#[test]
fn the_widest_party_line_puts_its_ki_on_a_line_of_its_own_whole_and_translated() {
    let mut e = on_the_widest_line();
    e.key(Key::Start);
    assert!(matches!(e.stage(), Stage::Write(_)), "{:?}", e.stage());
    let list = scene(&e);
    let english: Vec<String> =
        the_sheet(&list, None).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(
        english.contains(&"Party: Chiaotzu LV 20 > 999 (BP 8050 > 9999999999)".to_owned()),
        "{english:?}"
    );
    assert!(english.contains(&" (KI 40 > 9999)".to_owned()), "{english:?}");
    assert!(!english.iter().any(|t| t.contains('\u{2026}')), "nothing is cut: {english:?}");
    assert_sheet_clear(&the_sheet(&list, None));
    for (name, table) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        let (runs, left) = zh_tw_runs(the_sheet(&list, None), &table);
        assert!(left.is_empty(), "{name}: still English {left:?} in {runs:?}");
        for run in &runs {
            assert!(
                !run.contains("(KI") && !run.contains("(BP") && !run.contains("LV"),
                "{name}: {run:?}"
            );
        }
        assert!(
            runs.contains(&"隊伍：Chiaotzu ＬＶ 20 > 999（ＢＰ 8050 > 9999999999）".to_owned()),
            "{name}: {runs:?}"
        );
        assert!(runs.contains(&" （ＫＩ 40 > 9999）".to_owned()), "{name}: {runs:?}");
        assert_sheet_clear(&the_sheet(&list, Some(&table)));
    }
}

#[test]
fn with_the_zeni_and_the_bag_the_widest_line_takes_a_fourth_line_inside_the_sheet() {
    let mut e = on_the_widest_line();
    e.change_zeni(879);
    for _ in 0..3 {
        e.key(Key::R); // All, Allies, Tools
    }
    e.key(Key::X);
    for _ in 0..3 {
        e.key(Key::R);
    }
    e.key(Key::A);
    e.key(Key::B);
    e.key(Key::Start);
    let list = scene(&e);
    let lines: Vec<String> = the_sheet(&list, None)
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::Text { text, size, .. } if (*size - 18.0).abs() < 0.01 => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert_eq!(lines[1], " (KI 40 > 9999)");
    assert_eq!(lines[2], "Zeni: 120 > 999");
    assert!(lines[3].starts_with("Bag: "), "{lines:?}");
    assert_sheet_clear(&the_sheet(&list, None));
    for table in [zh_tw(), zh_hk()] {
        assert_sheet_clear(&the_sheet(&list, Some(&table)));
    }
}

#[test]
fn a_party_line_that_fits_keeps_its_ki_on_it() {
    // The BP and the KI (a level change moves the BP too, so LV, BP and KI together are the long line).
    let mut e = on_gohan();
    e.key(Key::Down);
    e.key(Key::Right); // BP +1
    e.key(Key::Down);
    e.change_ki(100);
    e.key(Key::Start);
    let sheet = the_sheet(&scene(&e), None);
    let texts: Vec<String> = sheet.texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(texts.contains(&"Party: Gohan (BP 8050 > 8051) (KI 40 > 140)".to_owned()), "{texts:?}");
    assert!(!texts.iter().any(|t| t.starts_with(" (KI")), "{texts:?}");
    for table in [zh_tw(), zh_hk()] {
        assert_sheet_clear(&the_sheet(&scene(&e), Some(&table)));
    }
}

#[test]
fn a_max_ki_that_did_not_move_is_not_on_the_write_sheet_though_its_delta_did() {
    // Gohan opens with max KI and KI 999 at LV 20; LV 21 keeps them at the cap (999) while the delta goes from 959 to 957.
    let mut sram = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = sram.slot(0).unwrap();
    let mut r = record(1, 20, 8050);
    r.set_max_ki(999);
    r.set_ki(999);
    slot.set_record(1, &r).unwrap();
    sram.set_slot(0, &slot).unwrap();
    let mut e = Editor::open(sram.as_bytes(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    e.key(Key::R);
    e.key(Key::Right);
    assert_eq!((gohan(&e).level(), gohan(&e).max_ki()), (21, 999));
    e.key(Key::Start);
    let texts: Vec<String> =
        the_sheet(&scene(&e), None).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(!texts.iter().any(|t| t.contains("(KI")), "{texts:?}");
    assert!(texts.contains(&"Party: Gohan LV 20 > 21 (BP 8050 > 8885)".to_owned()), "{texts:?}");
}

#[test]
fn a_line_that_fits_in_english_but_not_in_chinese_gives_its_ki_a_line_too() {
    // LV 20 > 21 moves the BP, and KI +100: 524.9 px of English, about 574.2 px of Chinese (`summary_width`).
    let mut e = on_gohan();
    e.key(Key::Right);
    e.key(Key::Down);
    e.key(Key::Down);
    e.change_ki(100);
    e.key(Key::Start);
    let list = scene(&e);
    let texts: Vec<String> = the_sheet(&list, None).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(texts.contains(&"Party: Gohan LV 20 > 21 (BP 8050 > 8885)".to_owned()), "{texts:?}");
    assert!(texts.contains(&" (KI 40 > 142)".to_owned()), "{texts:?}");
    for table in [zh_tw(), zh_hk()] {
        assert_sheet_clear(&the_sheet(&list, Some(&table)));
    }
}

#[test]
fn a_member_without_a_level_table_lists_its_ki_when_the_max_ki_changed() {
    // Nail (no level table), LV 5: max KI 10.
    let open = || {
        let mut e =
            Editor::open(&cartridge_with(8, 5, 500), &labels(), &Sidecar::empty(), [false; 3])
                .unwrap();
        e.key(Key::A);
        e.key(Key::R);
        assert_eq!(e.session().unwrap().members[1].name, "Nail");
        e
    };
    let mut e = open();
    e.key(Key::Down);
    e.key(Key::Down);
    e.change_ki(10);
    e.key(Key::Start);
    let texts: Vec<String> = scene(&e).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(texts.contains(&"Party: Nail (KI 10 > 20)".to_owned()), "{texts:?}");
    // The BP alone: no KI.
    let mut e = open();
    e.key(Key::Down);
    e.key(Key::Right);
    e.key(Key::Start);
    let texts: Vec<String> = scene(&e).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(texts.contains(&"Party: Nail (BP 500 > 501)".to_owned()), "{texts:?}");
}

/// Every run of the right window lies inside it, and no two of its runs overlap.
fn assert_right_panel_clear(list: &DrawList) {
    let w = super::draw::RIGHT_WINDOW;
    let runs: Vec<_> = boxes(list).into_iter().filter(|b| b.0 >= w.x).collect();
    for b in &runs {
        assert!(
            b.0 >= w.x && b.1 <= w.x + w.w && b.2 >= w.y && b.3 <= w.y + w.h,
            "{b:?} leaves the window"
        );
    }
    for (n, a) in runs.iter().enumerate() {
        for b in &runs[n + 1..] {
            let apart = a.1 + 2.0 <= b.0 || b.1 + 2.0 <= a.0 || a.3 <= b.2 || b.3 <= a.2;
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
}

#[test]
fn the_member_panel_draws_four_rows_inside_its_window_without_overlap() {
    let mut e = on_gohan();
    e.key(Key::Right); // LV 21
    e.key(Key::Down);
    e.key(Key::Right); // BP +1
    e.key(Key::Down);
    e.change_ki(100);
    e.key(Key::Down);
    e.change_zeni(879);
    let list = scene(&e);
    let texts: Vec<String> = list.texts().map(|(_, _, t)| t.to_owned()).collect();
    for label in ["LV", "BP", "KI", "Zeni"] {
        assert!(texts.iter().any(|t| t == label), "{label} in {texts:?}");
    }
    assert!(!texts.iter().any(|t| t == "Max KI"), "the KI row shows it");
    assert!(texts.iter().any(|t| t == "was 120"), "{texts:?}");
    assert_right_panel_clear(&list);
    // Unchanged zeni: its note.
    let e = on_gohan();
    assert!(scene(&e).texts().any(|(_, _, t)| t == "shared by the whole slot"));
    assert_right_panel_clear(&scene(&e));
}

#[test]
fn the_cursor_of_the_member_panel_sits_on_the_name_of_each_of_its_four_rows() {
    for (downs, label) in ["LV", "BP", "KI", "Zeni"].into_iter().enumerate() {
        let mut e = on_gohan();
        for _ in 0..downs {
            e.key(Key::Down);
        }
        let list = scene(&e);
        let cursors: Vec<f32> = list
            .ops()
            .iter()
            .filter_map(|op| match op {
                Op::Cursor { x, y } if *x >= super::draw::RIGHT_WINDOW.x => {
                    Some(y + crate::layout::CURSOR_HEIGHT / 2.0)
                }
                _ => None,
            })
            .collect();
        let (_, _, top, bottom, _) = boxes(&list)
            .into_iter()
            .find(|b| b.0 >= super::draw::RIGHT_WINDOW.x && b.4 == label)
            .unwrap();
        assert_eq!(cursors.len(), 1, "{label}: {cursors:?}");
        assert!(
            (top..=bottom).contains(&cursors[0]),
            "{label}: {} not in {top}..{bottom}",
            cursors[0]
        );
    }
}

#[test]
fn with_the_pack_a_four_digit_ki_and_a_ten_digit_bp_stay_inside_the_panel() {
    let mut e = with_the_pack(999, &ModsSidecar::empty(), &cartridge());
    e.change_level(979);
    e.change_bp(1_700_000_000);
    // The premise: four digits of max KI and ten of BP (its high bits in the wide record).
    assert!(gohan(&e).max_ki() > 999, "max KI {}", gohan(&e).max_ki());
    let bp = e.session().unwrap().members[1].bp();
    assert!(bp >= 1_000_000_000, "BP {bp}");
    assert_right_panel_clear(&scene(&e));
    assert_no_collision(&scene(&e));
}

#[test]
fn the_write_sheet_shows_the_ki_and_the_zeni() {
    let mut e = on_gohan();
    e.key(Key::Down);
    e.key(Key::Down);
    e.change_ki(100);
    e.key(Key::Down);
    e.change_zeni(879);
    e.key(Key::Start);
    let texts: Vec<String> = scene(&e).texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(texts.contains(&"Party: Gohan (KI 40 > 140)".to_owned()), "{texts:?}");
    assert!(texts.contains(&"Zeni: 120 > 999".to_owned()), "{texts:?}");
}

#[test]
fn the_write_sheet_counts_the_zeni_line_in_its_three_lines() {
    // Both members changed, a stack added and the zeni changed: the party gets the one line left.
    let mut e = editor();
    e.key(Key::A);
    e.key(Key::Right); // Goku LV 11
    e.key(Key::R);
    e.key(Key::Right); // Gohan LV 21
    e.change_zeni(879);
    for _ in 0..3 {
        e.key(Key::R); // All, Allies, Tools
    }
    e.key(Key::X);
    for _ in 0..3 {
        e.key(Key::R);
    }
    e.key(Key::A);
    e.key(Key::B);
    e.key(Key::Start);
    assert!(matches!(e.stage(), Stage::Write(_)), "{:?}", e.stage());
    let window = Rect::new(320.0, 150.0, 640.0, 400.0);
    let list = scene(&e);
    let from = list
        .ops()
        .iter()
        .position(|op| matches!(op, Op::Window { rect } if *rect == window))
        .expect("the sheet");
    let mut sheet = DrawList::new();
    for op in &list.ops()[from..] {
        sheet.push(op.clone());
    }
    let lines: Vec<(f32, String)> = extents(&sheet)
        .into_iter()
        .filter(|(_, _, _, t)| {
            t.starts_with("Party:") || t.starts_with("Zeni:") || t.starts_with("Bag:")
        })
        .map(|(_, _, y, t)| (y, t))
        .collect();
    let texts: Vec<&str> = lines.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(texts.len(), 3, "{texts:?}");
    // No member was named before the count: no "more".
    assert_eq!(texts[0], "Party: 2 members changed");
    assert_eq!(texts[1], "Zeni: 120 > 999");
    assert!(texts[2].starts_with("Bag: "), "{texts:?}");
    // In the sheet, above its note (332).
    for (left, right, _, text) in extents(&sheet) {
        assert!(left >= window.x && right <= window.right() - 8.0, "{text:?} {left} {right}");
    }
    assert!(lines.iter().all(|(y, _)| *y + 9.0 <= 332.0 - 8.0), "{lines:?}");
}

/// The zh-tw table of the language pack (`translations/zh-tw/ui-zh-tw.tsv`), as the app reads it.
fn zh_tw() -> crate::ui_text::UiText {
    crate::ui_text::UiText::parse(include_str!("../../../../translations/zh-tw/ui-zh-tw.tsv"))
}

/// The runs of `list` after the zh-tw table, and the runs among them that still hold an English word: a word that is
/// not a button's name (A, B, X, Y, L R, Start, Select), the N of a count, the P of the zeni (the table keeps it), nor a
/// name of the fixture's labels (the editor shows the labels it is given; the app gives it the translated ones). An
/// object's name and help line count only whole (`Obj{id}`, `Help {id}`): a lone "Obj" or "Help" of the screen's own
/// words is English.
fn zh_tw_runs(mut list: DrawList, table: &crate::ui_text::UiText) -> (Vec<String>, Vec<String>) {
    const KEPT: [&str; 10] = ["A", "B", "X", "Y", "L", "R", "N", "P", "Start", "Select"];
    let names = labels();
    let named = |word: &str| names.characters.iter().any(|c| c.name == word);
    // Longest first, so "Help 1" does not take the front of "Help 12".
    let mut whole: Vec<String> = names
        .objects
        .iter()
        .flat_map(|o| std::iter::once(o.name.clone()).chain(o.help.iter().cloned()))
        .collect();
    whole.sort_by_key(|s| std::cmp::Reverse(s.len()));
    list.map_text(|text| table.get(text));
    let runs: Vec<String> = list.texts().map(|(_, _, t)| t.to_owned()).collect();
    let english = runs
        .iter()
        .filter(|run| {
            let rest = whole.iter().fold((*run).clone(), |rest, s| rest.replace(s.as_str(), " "));
            rest.split(|c: char| !c.is_ascii_alphabetic())
                .any(|word| !word.is_empty() && !KEPT.contains(&word) && !named(word))
        })
        .cloned()
        .collect();
    (runs, english)
}

#[test]
fn with_the_zh_tw_table_the_editors_screens_keep_no_english_run() {
    let table = zh_tw();
    let check = |list: DrawList, what: &str| -> Vec<String> {
        let (runs, english) = zh_tw_runs(list, &table);
        assert!(english.is_empty(), "{what}: still English {english:?} in {runs:?}");
        runs
    };
    assert!(check(title_strip(), "title strip").contains(&"編輯存檔".to_owned()));
    let mut e = editor();
    assert!(check(scene(&e), "slot picker").contains(&"編輯存檔".to_owned()));
    e.key(Key::A);
    assert!(check(scene(&e), "party page").contains(&"存檔欄 01".to_owned()));
    // Gohan with a level and a BP of his own: the "was", the stops and the delta of the rows.
    e.key(Key::R);
    e.key(Key::Right);
    e.key(Key::Down);
    e.key(Key::Right);
    let member = check(scene(&e), "member panel");
    assert!(member.iter().any(|t| t.contains("比遊戲原值")), "{member:?}");
    assert!(
        member.contains(&"-- 編輯 --".to_owned())
            && member.contains(&"-- 隨等級變動 --".to_owned())
    );
    // Gohan's KI +100 and the zeni at 999, on both tables: the KI and zeni rows and the write sheet's lines.
    for (name, other) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        let check = |list: DrawList, what: &str| -> Vec<String> {
            let (runs, english) = zh_tw_runs(list, &other);
            assert!(english.is_empty(), "{name} {what}: still English {english:?} in {runs:?}");
            runs
        };
        let mut k = on_gohan();
        k.key(Key::Down);
        k.key(Key::Down);
        k.change_ki(100);
        k.key(Key::Down);
        k.change_zeni(879);
        let panel = check(scene(&k), "KI and zeni rows");
        assert!(
            panel.contains(&"ＫＩ".to_owned()) && panel.contains(&"金錢".to_owned()),
            "{name}: {panel:?}"
        );
        // The Chinese runs stay in the panel at the safe width (a CJK character a whole em).
        let mut translated = scene(&k);
        translated.map_text(|text| other.get(text));
        assert_right_panel_clear(&translated);
        k.key(Key::Start);
        let sheet = check(scene(&k), "write sheet with KI and zeni");
        assert!(sheet.contains(&"隊伍：Gohan（ＫＩ 40 > 140）".to_owned()), "{name}: {sheet:?}");
        assert!(sheet.contains(&"金錢：120 > 999".to_owned()), "{name}: {sheet:?}");
        assert_sheet_clear(&the_sheet(&scene(&k), Some(&other)));
    }
    for _ in 0..2 {
        e.key(Key::R);
    }
    assert!(check(scene(&e), "bag page").contains(&"背包".to_owned()));
    e.key(Key::X);
    assert!(check(scene(&e), "add object").contains(&"-- 加入卡牌 --".to_owned()));
    e.key(Key::B);
    e.key(Key::Start);
    let sheet = check(scene(&e), "write sheet");
    assert!(sheet.iter().any(|t| t.starts_with("把變更寫入存檔欄 01")), "{sheet:?}");
    assert!(sheet.iter().any(|t| t.starts_with("隊伍：Gohan ＬＶ")), "{sheet:?}");
    // The picker's question on the fixture's story object (26).
    let mut e = on_bag();
    e.key(Key::X);
    for _ in 0..26 {
        e.key(Key::R);
    }
    e.key(Key::A);
    assert!(matches!(e.stage(), Stage::Ask(..)));
    let ask = check(scene(&e), "story question");
    assert!(ask.iter().any(|t| t.starts_with("劇情會檢查這張卡牌。加入")), "{ask:?}");
    // 0.3.12: a pack's level cap (999) and the wide BP. Gohan past level 48, its cap's notice, a ten-digit BP whose
    // note is too long for the window (the short "+N  (Y)"), the BP's cap and floor, and the write sheet.
    let mut e = with_the_pack(999, &ModsSidecar::empty(), &cartridge());
    e.change_level(979);
    let wide = check(scene(&e), "member panel past level 48");
    assert!(
        wide.contains(&"ＬＶ 999".to_owned()) && wide.contains(&"原為 20  ·  上限 999".to_owned()),
        "{wide:?}"
    );
    e.change_level(1);
    let cap = check(scene(&e), "level cap notice");
    assert!(cap.contains(&"Gohan的等級上限是 ＬＶ 999。".to_owned()), "{cap:?}");
    e.change_bp(1_700_000_000);
    let long = check(scene(&e), "ten-digit BP");
    assert!(long.contains(&"原為 8050  ·  +1700000000  （Y）".to_owned()), "{long:?}");
    e.change_bp(20_000_000_000);
    let top = check(scene(&e), "BP cap");
    assert!(
        top.contains(&"ＢＰ 9999999999".to_owned())
            && top.contains(&"ＢＰ 上限是 9999999999。".to_owned()),
        "{top:?}"
    );
    e.change_bp(-20_000_000_000);
    let floor = check(scene(&e), "BP floor");
    assert!(floor.contains(&"ＢＰ 上限是 0。".to_owned()), "{floor:?}");
    assert!(
        floor.iter().any(|t| t.starts_with("原為 8050  ·  -") && t.ends_with("  （Y）")),
        "{floor:?}"
    );
    e.key(Key::Start);
    let sheet = check(scene(&e), "write sheet past level 48");
    assert!(sheet.contains(&"隊伍：Gohan ＬＶ 20 > 999（ＢＰ 8050 > 0）".to_owned()), "{sheet:?}");
    // The forms: Goku in Super Saiyan (3B) and Vegeta in a story form (4A) taken to Normal, on both tables: the form
    // rows, their help line and the write sheet's form lines.
    let mut vegeta = form_record(7, 20, 8050, 5);
    vegeta.set_unit_id(0x4A);
    let sram = cartridge_with_records(&[form_record(0, 10, 1000, 1), vegeta]);
    let mut checked = 0;
    for (name, other, super_saiyan) in
        [("zh-tw", zh_tw(), "超級賽亞人"), ("zh-hk", zh_hk(), "超級撒亞人")]
    {
        let check = |list: DrawList, what: &str| -> Vec<String> {
            let (runs, english) = zh_tw_runs(list, &other);
            assert!(english.is_empty(), "{name} {what}: still English {english:?} in {runs:?}");
            runs
        };
        let mut e = open_slot(&sram);
        e.key(Key::Up);
        e.key(Key::Right);
        e.key(Key::Right);
        let goku = check(scene(&e), "Goku's form row");
        assert!(goku.contains(&super_saiyan.to_owned()), "{name}: {goku:?}");
        assert!(goku.contains(&"原為 一般".to_owned()), "{name}: {goku:?}");
        assert!(
            goku.contains(&"招式與強弱會跟著變，劇情可能改回。".to_owned()),
            "{name}: {goku:?}"
        );
        e.key(Key::R);
        assert_eq!(current(&e).id, 7);
        let story = check(scene(&e), "Vegeta's story form");
        assert!(
            story.contains(&"劇情型態".to_owned()) && story.contains(&"型態".to_owned()),
            "{name}: {story:?}"
        );
        e.key(Key::Right);
        e.key(Key::Start);
        let sheet = check(scene(&e), "write sheet with forms");
        assert!(
            sheet.contains(&format!("型態：Goku（一般 > {super_saiyan}）")),
            "{name}: {sheet:?}"
        );
        assert!(sheet.contains(&"型態：Vegeta（劇情型態 > 一般）".to_owned()), "{name}: {sheet:?}");
        assert_sheet_clear(&the_sheet(&scene(&e), Some(&other)));
        checked += 1;
    }
    assert_eq!(checked, 2);
}

fn zh_hk() -> crate::ui_text::UiText {
    crate::ui_text::UiText::parse(include_str!("../../../../translations/zh-hk/ui-zh-hk.tsv"))
}

#[test]
fn both_tables_have_the_ki_and_zeni_rows_and_the_party_lines_with_ki() {
    for (name, table) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        let t = |s: &str| table.get(s).unwrap_or_else(|| panic!("{name}: no row for {s:?}"));
        assert_eq!(t("KI stops at 999."), "ＫＩ 上限是 999。", "{name}");
        assert_eq!(t("KI starts at 0."), "ＫＩ 下限是 0。", "{name}");
        assert_eq!(t("Zeni stops at 999."), "金錢上限是 999。", "{name}");
        assert_eq!(t("Zeni starts at 0."), "金錢下限是 0。", "{name}");
        assert_eq!(t("shared by the whole slot"), "整個存檔欄共用", "{name}");
        assert_eq!(t("Zeni: 120 > 999"), "金錢：120 > 999", "{name}");
        assert_eq!(t("Party: Gohan (KI 40 > 140)"), "隊伍：Gohan（ＫＩ 40 > 140）", "{name}");
        assert_eq!(
            t("Party: Gohan LV 20 > 21 (BP 8050 > 8452) (KI 40 > 142)"),
            "隊伍：Gohan ＬＶ 20 > 21（ＢＰ 8050 > 8452）（ＫＩ 40 > 142）",
            "{name}"
        );
        assert_eq!(
            t("Party: Gohan LV 20 > 21 (KI 40 > 142)"),
            "隊伍：Gohan ＬＶ 20 > 21（ＫＩ 40 > 142）",
            "{name}"
        );
        assert_eq!(
            t("Party: Gohan (BP 8050 > 9000) (KI 40 > 140)"),
            "隊伍：Gohan（ＢＰ 8050 > 9000）（ＫＩ 40 > 140）",
            "{name}"
        );
        // The lines without KI are as before.
        assert_eq!(
            t("Party: Gohan LV 20 > 999 (BP 8050 > 0)"),
            "隊伍：Gohan ＬＶ 20 > 999（ＢＰ 8050 > 0）",
            "{name}"
        );
    }
}

#[test]
fn both_tables_have_the_form_rows_and_the_new_party_counts() {
    // Hong Kong's table swaps 超級賽亞人 for 超級撒亞人 (the translations repo's hk_names.tsv), nothing else.
    for (name, table, super_saiyan) in
        [("zh-tw", zh_tw(), "超級賽亞人"), ("zh-hk", zh_hk(), "超級撒亞人")]
    {
        let t = |s: &str| table.get(s).unwrap_or_else(|| panic!("{name}: no row for {s:?}"));
        assert_eq!(t("Form"), "型態", "{name}");
        assert_eq!(t("Normal"), "一般", "{name}");
        assert_eq!(t("Kaioken"), "界王拳", "{name}");
        assert_eq!(t("Super Saiyan"), super_saiyan, "{name}");
        assert_eq!(t(STORY_FORM), "劇情型態", "{name}");
        assert_eq!(t(NO_MORE_FORMS), "這個方向沒有其他型態。", "{name}");
        assert_eq!(t(FORM_HELP), "招式與強弱會跟著變，劇情可能改回。", "{name}");
        assert_eq!(
            t("Form: Goku (Normal > Super Saiyan)"),
            format!("型態：Goku（一般 > {super_saiyan}）"),
            "{name}"
        );
        assert_eq!(t("was Story form"), "原為 劇情型態", "{name}");
        assert_eq!(t("Party: 1 more member changed"), "隊伍：另有 1 名隊員有變更", "{name}");
        assert_eq!(t("Party: 1 member changed"), "隊伍：1 名隊員有變更", "{name}");
        assert_eq!(t("Party: 2 members changed"), "隊伍：2 名隊員有變更", "{name}");
        // The order of the patterns: the plain count does not take the `more` one ("隊伍：2 more 名…").
        assert_eq!(t("Party: 2 more members changed"), "隊伍：另有 2 名隊員有變更", "{name}");
    }
}

#[test]
fn the_form_rows_help_line_fits_the_panel_in_english_and_in_chinese() {
    // The help line is cut to RIGHT_WINDOW.w - 52 at 16 px (draw.rs); a cut line would miss its row in the table.
    let room = super::draw::RIGHT_WINDOW.w - 52.0;
    assert!(crate::layout::text_width(FORM_HELP, SMALL_TEXT) <= room, "{FORM_HELP:?}");
    for (name, table) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        let zh = table.get(FORM_HELP).unwrap_or_else(|| panic!("{name}: no row for the help line"));
        // A Chinese character is a full em wide.
        assert!(zh.chars().count() as f32 * SMALL_TEXT <= room, "{name}: {zh:?}");
    }
}

#[test]
fn both_tables_have_the_rows_of_the_members_outside_the_party_and_of_the_ally_cards_tab() {
    // Upstream 0.3.16: the bag's tab Allies is called Ally cards, and the members who joined and wait outside the party are
    // listed after it, marked in the list and in their panel.
    let positions = super::draw::tab_positions();
    for (name, table) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        let t = |s: &str| table.get(s).unwrap_or_else(|| panic!("{name}: no row for {s:?}"));
        assert_eq!(t("Ally cards"), "援助卡牌", "{name}");
        assert_eq!(t("Not in the party"), "不在隊伍中", "{name}");
        assert_eq!(t("LV 8  \u{b7}  not in the party"), "ＬＶ 8  \u{b7}  不在隊伍中", "{name}");
        // The tab's Chinese fits before the Tools tab, laid out on the English word's width.
        assert!(
            drawn_width(&t("Ally cards"), SMALL_TEXT) + 2.0 <= positions[3] - positions[2],
            "{name}"
        );
        let check = |list: DrawList, what: &str| -> Vec<String> {
            let (runs, english) = zh_tw_runs(list, &table);
            assert!(english.is_empty(), "{name} {what}: still English {english:?} in {runs:?}");
            runs
        };
        let mut e = with_a_bench();
        let list = check(scene(&e), "party page with a member outside the party");
        assert!(list.contains(&"援助卡牌".to_owned()), "{name}: {list:?}");
        assert!(list.contains(&"ＬＶ 8  \u{b7}  不在隊伍中".to_owned()), "{name}: {list:?}");
        e.key(Key::R);
        let panel = check(scene(&e), "panel of the member outside the party");
        assert!(panel.contains(&"不在隊伍中".to_owned()), "{name}: {panel:?}");
    }
}

#[test]
fn with_the_zh_tw_table_the_latency_row_its_choices_and_its_help_are_chinese() {
    // The Look row under it is the picture's look (外觀), not the field menu's Look (調查) the table has for the map.
    use crate::options::Category;
    let table = zh_tw();
    let rows = Category::Video.rows();
    let row = rows.iter().position(|row| row.key == "video.latency").unwrap();
    for (choice, word) in [(0, "低"), (1, "平滑")] {
        let mut values: Vec<usize> =
            rows.iter().map(crate::options::RowDef::default_index).collect();
        values[row] = choice;
        let view = crate::view::OptionsView {
            category: Category::Video,
            row,
            values,
            confirm: None,
            video: None,
            controls: None,
        };
        let mut list = crate::screens::options_screen(&view);
        list.map_text(|text| table.get_in(Some("options"), text));
        let runs: Vec<String> = list.texts().map(|(_, _, t)| t.to_owned()).collect();
        assert!(runs.contains(&"延遲".to_owned()) && runs.contains(&word.to_owned()), "{runs:?}");
        assert!(
            runs.contains(&"外觀".to_owned()) && !runs.iter().any(|t| t.contains("調查")),
            "{runs:?}"
        );
        assert!(
            runs.concat().contains("「平滑」會在執行下一幀的同時繪製畫面：效能較好，但畫面晚一幀。「低」則每幀立即顯示。"),
            "{runs:?}"
        );
        for english in ["Latency", "Low", "Smooth", "frame", "Look"] {
            assert!(!runs.iter().any(|t| t.contains(english)), "{english}: {runs:?}");
        }
    }
}

#[test]
fn with_the_zh_tw_table_the_accessibility_text_group_is_text_not_the_menus_text_speed() {
    // The group of Text size and Language is the text (文字); the table's lone Text is the menu's text speed (速度).
    use crate::options::Category;
    let table = zh_tw();
    let rows = Category::Accessibility.rows();
    let row = rows.iter().position(|row| row.group == "Text").unwrap();
    let view = crate::view::OptionsView {
        category: Category::Accessibility,
        row,
        values: rows.iter().map(crate::options::RowDef::default_index).collect(),
        confirm: None,
        video: None,
        controls: None,
    };
    let mut list = crate::screens::options_screen(&view);
    list.map_text(|text| table.get_in(Some("options"), text));
    let runs: Vec<String> = list.texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(
        runs.contains(&"-- 文字 --".to_owned()) && runs.contains(&"文字大小".to_owned()),
        "{runs:?}"
    );
    assert!(!runs.iter().any(|t| t.contains("速度")), "{runs:?}");
}

#[test]
fn with_the_zh_tw_table_the_language_row_shows_the_name_and_its_help_holds_the_attribution() {
    // The translator's name is on the Language row's help: on the language's name it ran into the English choice
    // and past the window (the row is laid out with the name, then the table made it longer).
    use crate::options::Category;
    let _guard =
        crate::options::LANGUAGES_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    crate::options::offer_languages(vec![crate::language::Locale {
        language: crate::language::Language::from_code("zh-tw").unwrap(),
        name: "繁體中文（台灣）".to_owned(),
    }]);
    let table = zh_tw();
    let rows = Category::Accessibility.rows();
    let row = rows.iter().position(|row| row.key == crate::language::Language::KEY).unwrap();
    let mut values: Vec<usize> = rows.iter().map(crate::options::RowDef::default_index).collect();
    values[row] = 1;
    let view = crate::view::OptionsView {
        category: Category::Accessibility,
        row,
        values,
        confirm: None,
        video: None,
        controls: None,
    };
    let mut list = crate::screens::options_screen(&view);
    crate::options::offer_languages(Vec::new());
    list.map_text(|text| table.get_in(Some("options"), text));
    let runs: Vec<String> = list.texts().map(|(_, _, t)| t.to_owned()).collect();
    assert!(runs.contains(&"繁體中文（台灣）".to_owned()), "{runs:?}");
    assert!(!runs.iter().any(|t| t.contains("By Ming Liu")), "{runs:?}");
    assert!(
        runs.concat().contains("取自資料夾裡的譯文。繁體中文（台灣）翻譯：Ming Liu"),
        "{runs:?}"
    );
    // Each run inside the window's frame, at the widths the CJK face draws (an em for a non-ASCII character).
    let wide = |text: &str, size: f32| {
        text.chars()
            .map(|c| if c.is_ascii() { crate::layout::ADVANCE * size } else { size })
            .sum::<f32>()
    };
    let mut drawn = Vec::new();
    for op in list.ops() {
        if let Op::Text { x, y, text, size, align, .. } = op {
            let width = wide(text, *size);
            let left = match align {
                Align::Left => *x,
                Align::Right => x - width,
                Align::Centre => x - width / 2.0,
            };
            assert!(
                left >= crate::layout::MARGIN && left + width <= WIDTH - crate::layout::MARGIN,
                "{text}: {left}..{}",
                left + width
            );
            drawn.push((left, left + width, *y, text.clone()));
        }
    }
    for (n, a) in drawn.iter().enumerate() {
        for b in &drawn[n + 1..] {
            if (a.2 - b.2).abs() < 1.0 {
                assert!(a.1 + 2.0 <= b.0 || b.1 + 2.0 <= a.0, "{a:?} runs into {b:?}");
            }
        }
    }
}

#[test]
fn a_character_who_joined_and_waits_outside_the_party_is_listed_after_the_party() {
    let e = with_a_bench();
    let members = &e.session().unwrap().members;
    assert_eq!(members.iter().map(|m| m.id).collect::<Vec<_>>(), [0, 3], "Goku, then Krillin");
    assert_eq!(members.iter().map(|m| m.position).collect::<Vec<_>>(), [Some(0), None]);
    assert!(members[0].in_party() && !members[1].in_party());
    assert_eq!((members[1].name.as_str(), members[1].level()), ("Krillin", 8));
    // The noise of a character who never joined is not a member; nor is a blank record (the test cartridge's other records).
    assert!(!joined(&Record::blank(), 5));
    let mut noise = Record::blank();
    noise.set_character_id(4);
    noise.set_level(30);
    assert!(!joined(&noise, 4), "no maximum HP");
    noise.set_max_hp(300);
    noise.set_hp(301);
    assert!(!joined(&noise, 4), "HP above its maximum");
    noise.set_hp(300);
    assert!(joined(&noise, 4));
    assert!(!joined(&noise, 5), "the record is another character's");
    // A party of two with no bench is what it was.
    let mut plain = editor();
    plain.key(Key::A);
    assert_eq!(plain.session().unwrap().members.len(), 2);
}

#[test]
fn l_and_r_walk_the_members_outside_the_party_before_the_bag_pages() {
    let mut e = with_a_bench();
    assert_eq!(e.session().unwrap().member, 0);
    e.key(Key::R);
    let session = e.session().unwrap();
    assert_eq!((session.page, session.member), (Page::Party, 1), "Krillin, not the bag");
    e.key(Key::R);
    assert_eq!(e.session().unwrap().page, Page::All);
    e.key(Key::L);
    assert_eq!(
        (e.session().unwrap().page, e.session().unwrap().member),
        (Page::Party, 1),
        "back from the bag to the last member"
    );
    assert_eq!(Page::Allies.label(), "Ally cards", "the bag's tab of the cards of the allies");
}

#[test]
fn a_member_outside_the_party_is_edited_and_written_back_like_the_others() {
    let mut e = with_a_bench();
    e.key(Key::R);
    for _ in 0..4 {
        e.key(Key::Right);
    }
    let krillin = e.session().unwrap().members[1].clone();
    assert_eq!(krillin.level(), 12);
    assert_eq!(krillin.record.exp(), 12 * 12 * 10, "the row's own EXP");
    e.key(Key::Down);
    for _ in 0..50 {
        e.key(Key::Right);
    }
    assert_eq!(e.session().unwrap().members[1].bp(), krillin.bp() + 50);
    assert!(e.changed());
    assert_eq!(e.change_count(), 1);
    e.key(Key::Start);
    assert_eq!(e.stage(), Stage::Write(2));
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::A);
    let commit = e.take_commit().expect("a write");
    assert_eq!(commit.edited, [(None, 3)], "no party position");
    let slot = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    let written = slot.record(3).unwrap();
    assert_eq!(
        (written.level(), written.bp(), written.max_hp()),
        (12, krillin.bp() as u32 + 50, 120)
    );
    assert_eq!(slot.party(), [0], "the party is as it was");
    assert_eq!(slot.record(0).unwrap().bp(), 1000, "an unchanged member is untouched");
    assert_eq!(slot.record(4).unwrap().level(), 200, "the noise is left as it was");
    // Opened again, he reads back as written, and is not marked as changed.
    let mut again = Editor::open(&commit.sram, &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    again.key(Key::A);
    assert_eq!(again.session().unwrap().members[1].level(), 12);
    assert!(!again.changed());
}

#[test]
fn a_member_outside_the_party_has_no_wide_bp_and_keeps_his_wide_level() {
    let mut e =
        Editor::open(&cartridge_with_a_bench(), &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.set_progression(Some(999), &ModsSidecar::empty());
    e.key(Key::A);
    e.key(Key::R);
    assert_eq!(e.session().unwrap().members[1].id, 3);
    e.change_level(500);
    let member = e.session().unwrap().members[1].clone();
    assert_eq!(
        (member.level(), member.wide.level),
        (508, 508),
        "the wide level is kept by character"
    );
    assert_eq!(member.bp(), BENCHED_BP_MAX, "the BP stops at the record's 24 bits");
    assert_eq!(member.wide.bp_high, 0);
    assert_eq!(e.bp_max_of(&member), BENCHED_BP_MAX);
    assert_eq!(e.bp_max(), BP_MAX_WIDE, "the party's members go higher");
    e.key(Key::Down);
    e.key(Key::Right);
    assert_eq!(e.notice(), Some("BP stops at 16777215."));
    // Y puts the BP back at the table's value, cut at the same place.
    e.key(Key::Y);
    assert_eq!(e.session().unwrap().members[1].bp(), BENCHED_BP_MAX);
    // The write drops no party slot's high part and keeps the level by character.
    e.stage = Stage::Write(0);
    e.key(Key::A);
    let commit = e.take_commit().unwrap();
    assert_eq!(commit.edited, [(None, 3)]);
    let mut mods = ModsSidecar::empty();
    let mut high = vec![0_u8; HIGH_BYTES];
    high[0] = 9; // Goku's part of the party (position 0) stays
    mods.store(0, commit.old_checksum, ModState { flags: None, high: Some(high), levels: None });
    rekeyed(&commit, &mut mods);
    let state = mods.entry_for(0, commit.new_checksum).unwrap();
    assert_eq!(state.high.as_ref().unwrap()[0], 9, "Goku's high part is untouched");
    let levels = state.levels.as_ref().unwrap();
    assert_eq!(u16::from_le_bytes([levels[6], levels[7]]), 508, "Krillin's wide level");
}

#[test]
fn the_ally_cards_tab_has_room_and_the_list_scrolls_with_more_members_than_rows() {
    // The four tabs, laid out one after the other.
    let positions = super::draw::tab_positions();
    assert!(positions[3] > positions[2] + crate::layout::text_width("Ally cards", SMALL_TEXT));
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    let list = scene(&with_a_bench());
    let texts: Vec<&str> = list
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"Ally cards") && !texts.contains(&"Allies"));
    assert!(texts.contains(&"LV 8  \u{b7}  not in the party"), "the bench is marked in the list");
    assert!(texts.contains(&"1/9"), "the count is the party's");
    let mut e = with_a_bench();
    e.key(Key::R);
    let texts: Vec<String> = scene(&e)
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "Not in the party"), "the panel says so");
}

// ---- Forms ----

/// The unit of each character in the party list, as the game has it (`party_unit_ids`, `ssd-catalogue/src/characters.rs:175`).
const PARTY_UNIT_IDS: [u8; 12] = [0, 9, 1, 10, 11, 12, 13, 0x50, 0x22, 0x23, 0x24, 0x61];

/// A record as [`record`] with the game's unit of character `id`, `class` at `+1B` and a defence of `0x1E` at `+17`.
fn form_record(id: u8, level: u8, bp: u32, class: u8) -> Record {
    let mut r = record(id, level, bp);
    r.set_unit_id(PARTY_UNIT_IDS[usize::from(id)]);
    r.0[CLASS_AT] = class;
    r.0[DEFENCE_AT] = 0x1E;
    r
}

/// A cartridge as [`cartridge`] whose slot 0 has `records` as its party, in their order.
fn cartridge_with_records(records: &[Record]) -> Vec<u8> {
    let mut file = SaveFile::from_bytes(&cartridge()).unwrap();
    let mut slot = file.slot(0).unwrap();
    for r in records {
        slot.set_record(r.character_id(), r).unwrap();
    }
    let party: Vec<u8> = records.iter().map(Record::character_id).collect();
    slot.set_party(&party).unwrap();
    file.set_slot(0, &slot).unwrap();
    file.as_bytes().to_vec()
}

/// Slot 0 with the party Goku (unit 00, LV 10), Gohan (09, LV 20) and Vegeta (50, LV 20): `+1B` 1, 2 and 3, `+17` 0x1E.
fn cartridge_with_forms() -> Vec<u8> {
    cartridge_with_records(&[
        form_record(0, 10, 1000, 1),
        form_record(1, 20, 8050, 2),
        form_record(7, 20, 8050, 3),
    ])
}

/// Slot 0 with Goku in a story form (3A) and Vegeta in one (4A), each with a class and a defence unlike any form of the list.
fn cartridge_off_the_list() -> Vec<u8> {
    let mut goku = form_record(0, 10, 1000, 5);
    goku.set_unit_id(0x3A);
    goku.0[DEFENCE_AT] = 0x19;
    let mut vegeta = form_record(7, 20, 8050, 5);
    vegeta.set_unit_id(0x4A);
    vegeta.0[DEFENCE_AT] = 0x19;
    cartridge_with_records(&[goku, vegeta])
}

/// Slot 0 with Goku alone in the party and Vegeta (unit 50) who joined and waits outside it (his flags cleared).
fn cartridge_with_vegeta_on_the_bench() -> Vec<u8> {
    let mut file = SaveFile::blank();
    let mut slot = Slot::empty();
    slot.set_record(0, &form_record(0, 10, 1000, 1)).unwrap();
    let mut vegeta = form_record(7, 20, 8050, 3);
    vegeta.set_flags(0);
    slot.set_record(7, &vegeta).unwrap();
    slot.set_party(&[0]).unwrap();
    file.set_slot(0, &slot).unwrap();
    file.as_bytes().to_vec()
}

/// Slot 0 with Gohan alone in the party, in unit `unit` with `class` at `+1B` and `defence` at `+17`.
fn cartridge_with_gohan_in(unit: u8, class: u8, defence: u8) -> Vec<u8> {
    let mut gohan = form_record(1, 20, 8050, class);
    gohan.set_unit_id(unit);
    gohan.0[DEFENCE_AT] = defence;
    cartridge_with_records(&[gohan])
}

fn open_slot(sram: &[u8]) -> Editor {
    let mut e = Editor::open(sram, &labels(), &Sidecar::empty(), [false; 3]).unwrap();
    e.key(Key::A);
    e
}

/// The member under the cursor.
fn current(e: &Editor) -> &Member {
    let session = e.session().unwrap();
    &session.members[session.member]
}

fn units(forms: &[Form]) -> Vec<u8> {
    forms.iter().map(|form| form.unit).collect()
}

/// The unit, the class (`+1B`) and the defence (`+17`) of a record.
fn form_bytes(r: &Record) -> (u8, u8, u8) {
    (r.unit_id(), r.0[CLASS_AT], r.0[DEFENCE_AT])
}

/// Start, then Write: the commit and the slot it wrote.
fn write_out(e: &mut Editor) -> (Commit, Slot) {
    e.key(Key::Start);
    assert_eq!(e.stage(), Stage::Write(2));
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::A);
    let commit = e.take_commit().expect("a write");
    let slot = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap();
    (commit, slot)
}

#[test]
fn forms_are_listed_for_goku_and_vegeta_by_character_id() {
    assert_eq!(units(forms_of(0)), [0x00, 0x39, 0x3B]);
    assert_eq!(units(forms_of(7)), [0x50, 0x4B]);
    // Gohan (Task 6): Normal and Super Saiyan 2, a preview.
    assert_eq!(units(forms_of(1)), [0x09, 0x3F]);
    for id in [2, 3, 4, 5, 6, 8, 9, 10, 11] {
        assert!(forms_of(id).is_empty(), "character {id} has no forms");
    }
    assert_eq!(forms_of(0x77), []);
    // The class (the unit table's byte 0, for `+1B`) and the defence (its byte 9, for `+17`) of each form (plan, behaviour 1).
    let table = |forms: &[Form]| {
        forms.iter().map(|f| (f.unit, f.class, f.defence, f.name, f.preview)).collect::<Vec<_>>()
    };
    assert_eq!(
        table(forms_of(0)),
        [
            (0x00, 1, 0x1E, "Normal", false),
            (0x39, 0, 0x1E, "Kaioken", false),
            (0x3B, 6, 0x1E, "Super Saiyan", false)
        ]
    );
    assert_eq!(
        table(forms_of(7)),
        [(0x50, 3, 0x1E, "Normal", false), (0x4B, 6, 0x32, "Super Saiyan", false)]
    );
    // 3F's defence is 0 in the ROM (every hit fatal); the enhanced mode's fix (Task 6B) gives it the normal Gohan's 1E, and the
    // table writes that.
    assert_eq!(
        table(forms_of(1)),
        [(0x09, 2, 0x1E, "Normal", false), (0x3F, 6, 0x1E, "Super Saiyan 2", true)]
    );
}

#[test]
fn the_form_table_is_one_row_per_character() {
    let mut ids: Vec<u8> = FORMS.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), FORMS.len(), "one row a character");
    let mut checked = 0;
    for (id, forms) in FORMS {
        assert_eq!(
            forms.first().map(|form| form.unit),
            Some(PARTY_UNIT_IDS[usize::from(*id)]),
            "character {id}: the first form is the party's own unit"
        );
        let mut each = units(forms);
        each.sort_unstable();
        each.dedup();
        assert_eq!(each.len(), forms.len(), "character {id}: a unit once");
        checked += 1;
    }
    assert!(checked > 0, "no row checked");
}

#[test]
fn the_form_row_is_above_the_level_row_for_those_with_forms_only() {
    let mut e = open_slot(&cartridge_with_forms());
    assert_eq!(e.session().unwrap().row, Row::Level, "the level row when the slot opens");
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form);
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form, "Up stops at the form row");
    e.key(Key::Down);
    assert_eq!(e.session().unwrap().row, Row::Level);
    // Gohan has forms too (Task 6).
    e.key(Key::R);
    assert_eq!(current(&e).id, 1);
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form);
    // Krillin has none.
    let mut k = open_slot(&cartridge_with(3, 8, 500));
    k.key(Key::R);
    assert_eq!(current(&k).id, 3);
    k.key(Key::Up);
    assert_eq!(k.session().unwrap().row, Row::Level);
}

#[test]
fn left_and_right_walk_the_forms_and_stop_at_either_end() {
    let mut e = open_slot(&cartridge_with_forms());
    e.key(Key::Up);
    e.key(Key::Right);
    assert_eq!(current(&e).record.unit_id(), 0x39);
    e.key(Key::Right);
    assert_eq!(current(&e).record.unit_id(), 0x3B);
    assert_eq!(e.notice(), None);
    e.key(Key::Right);
    assert_eq!(current(&e).record.unit_id(), 0x3B);
    assert_eq!(e.notice(), Some("No more forms this way."));
    for _ in 0..NOTICE_FRAMES {
        e.tick();
    }
    assert_eq!(e.notice(), None);
    e.key(Key::Left);
    e.key(Key::Left);
    assert_eq!(current(&e).record.unit_id(), 0x00);
    assert_eq!(e.notice(), None);
    e.key(Key::Left);
    assert_eq!(current(&e).record.unit_id(), 0x00);
    assert_eq!(e.notice(), Some("No more forms this way."));
    // A held key steps one form at a time.
    e.step(1, 1000);
    assert_eq!(current(&e).record.unit_id(), 0x39);
}

#[test]
fn the_member_is_known_by_its_character_id_not_its_unit() {
    // Listed in the party under another id, with another's unit: the character byte decides.
    let member = |id: u8, character: u8, unit: u8| {
        let mut r = record(character, 20, 8050);
        r.set_unit_id(unit);
        Member {
            id,
            name: String::new(),
            face: None,
            record: r,
            opened: r,
            wide: Wide::default(),
            opened_wide: Wide::default(),
            position: Some(0),
        }
    };
    let vegeta = member(0, 7, 0x3B);
    assert_eq!(units(vegeta.forms()), [0x50, 0x4B], "Vegeta's list");
    assert_eq!(vegeta.form_name(), "Story form", "3B is not Vegeta's");
    assert_eq!(rows_of(&vegeta)[0], Row::Form);
    let krillin = member(0, 3, 0x00);
    assert_eq!(krillin.forms(), []);
    assert_eq!(rows_of(&krillin), &PARTY_ROWS, "no form row");
}

#[test]
fn a_unit_off_the_list_is_kept_and_shown_as_a_story_form() {
    let sram = cartridge_off_the_list();
    let mut checked = 0;
    for (at, unit, first) in [(0, 0x3A, 0x00), (1, 0x4A, 0x50)] {
        // Only the level: the unit, the class and the defence are written back as they were.
        let mut e = open_slot(&sram);
        for _ in 0..at {
            e.key(Key::R);
        }
        let (id, opened) = (current(&e).id, current(&e).opened);
        assert_eq!(opened.unit_id(), unit);
        assert_eq!(
            (current(&e).form_name(), current(&e).opened_form_name()),
            ("Story form", "Story form")
        );
        e.key(Key::Right);
        assert_eq!(current(&e).record.level(), opened.level() + 1);
        assert!(!current(&e).form_changed());
        let (_, slot) = write_out(&mut e);
        let written = slot.record(id).unwrap();
        assert_eq!(written.level(), opened.level() + 1);
        assert_eq!(form_bytes(&written), form_bytes(&opened), "unit {unit:#04x}");
        // The form row: Right goes into the list, Left back to the story form, which is the record as opened.
        let mut e = open_slot(&sram);
        for _ in 0..at {
            e.key(Key::R);
        }
        e.key(Key::Up);
        assert_eq!(e.session().unwrap().row, Row::Form);
        e.key(Key::Right);
        assert_eq!(current(&e).record.unit_id(), first);
        assert_eq!(current(&e).form_name(), "Normal");
        assert_eq!(current(&e).opened_form_name(), "Story form");
        e.key(Key::Left);
        assert_eq!(current(&e).record, opened, "unit {unit:#04x}: back as it was");
        assert_eq!(e.notice(), None);
        e.key(Key::Left);
        assert_eq!(current(&e).record, opened);
        assert_eq!(e.notice(), Some("No more forms this way."));
        // Y: back to the story form.
        e.key(Key::Right);
        e.key(Key::Y);
        assert_eq!(current(&e).record.unit_id(), unit);
        assert_eq!(current(&e).record, opened);
        assert!(!e.changed());
        checked += 1;
    }
    assert_eq!(checked, 2);
}

#[test]
fn a_form_changed_and_back_is_no_change() {
    let mut e = open_slot(&cartridge_with_forms());
    e.key(Key::Up);
    e.key(Key::Right);
    assert!(e.changed() && current(&e).form_changed());
    e.key(Key::Left);
    assert!(!e.changed(), "Right then Left");
    assert_eq!(current(&e).record, current(&e).opened);
    e.key(Key::Right);
    e.key(Key::Right);
    e.key(Key::Y);
    assert!(!e.changed(), "Right, Right then Y");
    assert_eq!(current(&e).record, current(&e).opened);
    e.key(Key::Start);
    assert_eq!(e.stage(), Stage::Slots);
    assert_eq!(e.notice(), Some("Nothing changed."));
    assert!(e.take_commit().is_none());
}

#[test]
fn a_form_change_is_written_with_its_class_and_defence_and_the_cheats_mark() {
    let mut e = open_slot(&cartridge_with_forms());
    let opened: Vec<(u8, Record)> =
        e.session().unwrap().members.iter().map(|m| (m.id, m.opened)).collect();
    e.key(Key::Up);
    e.key(Key::Right);
    e.key(Key::Right);
    assert_eq!(current(&e).form_name(), "Super Saiyan");
    assert!(current(&e).form_changed() && current(&e).form_only());
    e.key(Key::R); // Gohan
    e.key(Key::R); // Vegeta
    assert_eq!(current(&e).id, 7);
    e.key(Key::Up);
    e.key(Key::Right);
    assert_eq!(current(&e).form_name(), "Super Saiyan");
    let (_, slot) = write_out(&mut e);
    let mut checked = 0;
    for (id, before) in &opened {
        let written = slot.record(*id).unwrap();
        let expected = match id {
            0 => (0x3B, 6, 0x1E),
            7 => (0x4B, 6, 0x32),
            _ => form_bytes(before),
        };
        assert_eq!(form_bytes(&written), expected, "character {id}");
        for at in (0..written.0.len()).filter(|at| ![1, CLASS_AT, DEFENCE_AT].contains(at)) {
            assert_eq!(written.0[at], before.0[at], "character {id}, byte {at:#04x}");
        }
        checked += 1;
    }
    assert_eq!(checked, 3);
    assert!(matches!(e.cards()[0], Card::Game { cheats: true, .. }), "the CHEATS mark");
}

#[test]
fn a_save_whose_forms_were_not_touched_keeps_them_byte_for_byte() {
    let sram = cartridge_with_forms();
    // Only the levels, each member's.
    let mut e = open_slot(&sram);
    let opened: Vec<(u8, Record)> =
        e.session().unwrap().members.iter().map(|m| (m.id, m.opened)).collect();
    for _ in 0..opened.len() {
        e.key(Key::Right);
        e.key(Key::R);
    }
    let (_, slot) = write_out(&mut e);
    let mut checked = 0;
    for (id, before) in &opened {
        let written = slot.record(*id).unwrap();
        assert_eq!(written.level(), before.level() + 1, "character {id}");
        assert_eq!(form_bytes(&written), form_bytes(before), "character {id}");
        checked += 1;
    }
    assert_eq!(checked, 3);
    // Only the zeni: every record as it was.
    let mut e = open_slot(&sram);
    for _ in 0..3 {
        e.key(Key::Down);
    }
    assert_eq!(e.session().unwrap().row, Row::Zeni);
    e.key(Key::Right);
    let (_, slot) = write_out(&mut e);
    for (id, before) in &opened {
        assert_eq!(slot.record(*id).unwrap(), *before, "character {id}");
    }
}

#[test]
fn a_level_change_keeps_the_form() {
    let mut e = open_slot(&cartridge_with_forms());
    let g = e.labels().growth[0].clone();
    // A KI bonus of 5, then Super Saiyan, then a level up.
    e.key(Key::Down);
    e.key(Key::Down);
    for _ in 0..5 {
        e.key(Key::Right);
    }
    e.key(Key::Up);
    e.key(Key::Up);
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form);
    e.key(Key::Right);
    e.key(Key::Right);
    e.key(Key::Down);
    let before = current(&e).record;
    let (bp_delta, ki_bonus) = (delta_of(&g, &before), ki_delta(&g, false, 10, before.max_ki()));
    assert_eq!(ki_bonus, 5);
    e.key(Key::Right);
    let r = current(&e).record;
    assert_eq!(r.level(), 11);
    assert_eq!(form_bytes(&r), (0x3B, 6, 0x1E), "the form stays");
    assert_eq!(delta_of(&g, &r), bp_delta, "the BP's delta follows the level");
    assert_eq!(ki_delta(&g, false, 11, r.max_ki()), ki_bonus, "and so does the KI's");
    assert_eq!(r.ki(), r.max_ki(), "the KI is full");
    assert!(current(&e).form_changed() && !current(&e).form_only());
    let (_, slot) = write_out(&mut e);
    assert_eq!(slot.record(0).unwrap(), r);
}

#[test]
fn walking_to_a_member_without_forms_leaves_the_form_row_for_the_level_row() {
    // Goku, then Krillin (Gohan has forms since Task 6).
    let mut e = open_slot(&cartridge_with_records(&[
        form_record(0, 10, 1000, 1),
        form_record(3, 8, 500, 4),
    ]));
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form);
    e.key(Key::R);
    assert_eq!(current(&e).id, 3);
    assert_eq!(e.session().unwrap().row, Row::Level, "Krillin has no form row");
    let before = current(&e).record;
    e.key(Key::Left);
    let after = current(&e).record;
    assert_eq!(after.level(), before.level() - 1, "Left lowers the level");
    assert_eq!(after.unit_id(), before.unit_id(), "not the form");
}

#[test]
fn a_member_outside_the_party_takes_a_form_too() {
    let mut e = open_slot(&cartridge_with_vegeta_on_the_bench());
    e.key(Key::R);
    assert_eq!(current(&e).id, 7);
    assert!(!current(&e).in_party());
    assert_eq!(rows_of(current(&e))[0], Row::Form);
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form);
    e.key(Key::Right);
    let (_, slot) = write_out(&mut e);
    let vegeta = slot.record(7).unwrap();
    assert_eq!(form_bytes(&vegeta), (0x4B, 6, 0x32));
    assert_eq!(vegeta.flags(), 0, "still outside the party");
    assert_eq!(slot.party(), [0]);
}

#[test]
fn a_form_only_change_keeps_the_wide_bp() {
    let sram = cartridge_with_forms();
    let mut high = vec![0_u8; HIGH_BYTES];
    high[0] = 7; // Goku, party position 0
    high[2 * 2] = 3; // Vegeta, party position 2
    high[0x20 + 2 * 7] = 3; // the snapshot of character 7
    let mut mods = ModsSidecar::empty();
    mods.store(
        0,
        checksum_word(&sram, 0),
        ModState { flags: None, high: Some(high.clone()), levels: None },
    );
    let mut e = with_the_pack(999, &mods, &sram);
    e.key(Key::R);
    assert_eq!((current(&e).id, current(&e).wide.bp_high), (7, 3));
    e.key(Key::Up);
    e.key(Key::Right);
    assert!(current(&e).form_only());
    e.stage = Stage::Write(0);
    e.key(Key::A);
    let commit = e.take_commit().unwrap();
    let written = SaveFile::from_bytes(&commit.sram).unwrap().slot(0).unwrap().record(7).unwrap();
    assert_eq!(form_bytes(&written), (0x4B, 6, 0x32));
    rekeyed(&commit, &mut mods);
    let state = mods.entry_for(0, commit.new_checksum).expect("the state follows the slot");
    assert_eq!(state.high.as_ref(), Some(&high), "the wide BP's high parts are as they were");
}

// ---- Forms: the layout ----

/// The band of the form row: right of the portrait (its right edge 862), under the line of the place in the party (y 118) and
/// above "-- Edit --" (y 212).
const FORM_BAND: Rect = Rect::new(872.0, 134.0, 222.0, 62.0);

/// The runs of the right window whose middle lies between `from` and `to`: (x, y, text).
fn panel_runs(list: &DrawList, from: f32, to: f32) -> Vec<(f32, f32, String)> {
    list.texts()
        .filter(|(x, y, _)| *x >= super::draw::RIGHT_WINDOW.x && (from..=to).contains(y))
        .map(|(x, y, t)| (x, y, t.to_owned()))
        .collect()
}

/// The cursors of the right window, at their top-left corners.
fn panel_cursors(list: &DrawList) -> Vec<(f32, f32)> {
    list.ops()
        .iter()
        .filter_map(|op| match op {
            Op::Cursor { x, y } if *x >= super::draw::RIGHT_WINDOW.x => Some((*x, *y)),
            _ => None,
        })
        .collect()
}

/// Whether two positions are the same, to a hundredth of a pixel.
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn lights_the_form_band(list: &DrawList) -> bool {
    list.ops().iter().any(|op| matches!(op, Op::Fill { rect, .. } if *rect == FORM_BAND))
}

#[test]
fn the_form_row_sits_beside_the_portrait_and_the_four_rows_keep_their_places() {
    let places = |list: &DrawList| -> Vec<(f32, f32)> {
        ["LV", "BP", "KI", "Zeni"]
            .iter()
            .map(|label| {
                list.texts()
                    .find(|(x, _, t)| *x >= super::draw::RIGHT_WINDOW.x && t == label)
                    .map(|(x, y, _)| (x, y))
                    .unwrap_or_else(|| panic!("no {label}"))
            })
            .collect()
    };
    let goku = open_slot(&cartridge_with_forms());
    assert_eq!(current(&goku).id, 0);
    let mut krillin = open_slot(&cartridge_with(3, 8, 500));
    krillin.key(Key::R);
    assert_eq!(current(&krillin).id, 3);
    let four = [(742.0, 242.0), (742.0, 302.0), (742.0, 362.0), (742.0, 422.0)];
    assert_eq!(places(&scene(&goku)), four, "Goku");
    assert_eq!(places(&scene(&krillin)), four, "Krillin");
    // Goku's form row: the form at 152, its note at (906, 180).
    let row = panel_runs(&scene(&goku), 130.0, 200.0);
    assert!(row.iter().any(|(_, y, t)| same(*y, 152.0) && t == "Normal"), "{row:?}");
    assert!(row.iter().any(|(x, y, t)| (*x, *y) == (906.0, 180.0) && t == "Form"), "{row:?}");
    // Krillin has none (Gohan has had his since Task 6).
    let list = scene(&krillin);
    assert_eq!(panel_runs(&list, 130.0, 200.0), [], "Krillin");
    assert!(
        !list.ops().iter().any(|op| matches!(op, Op::Arrow { y, .. } if *y < 200.0)),
        "Krillin"
    );
    // Vegeta, who waits outside the party, has his form row under "Not in the party".
    let mut vegeta = open_slot(&cartridge_with_vegeta_on_the_bench());
    vegeta.key(Key::R);
    assert_eq!(current(&vegeta).id, 7);
    let list = scene(&vegeta);
    assert!(list.texts().any(|(_, y, t)| same(y, 118.0) && t == "Not in the party"));
    let row = panel_runs(&list, 130.0, 200.0);
    assert!(row.iter().any(|(_, y, t)| same(*y, 152.0) && t == "Normal"), "{row:?}");
    assert_right_panel_clear(&list);
    // Each form's name, in English and with both tables: the panel stays clear, and the stepper's two arrows and its value lie
    // in the band, right of the row's cursor.
    // Task 6: Gohan's Normal, his Super Saiyan 2 (too wide for 20 px: drawn at 16) and his Namek unit (42, likewise).
    let tables = [("en", None), ("zh-tw", Some(zh_tw())), ("zh-hk", Some(zh_hk()))];
    let mut checked = 0;
    for (sram, member, rights, form) in [
        (cartridge_with_forms(), 0, 0, "Normal"),
        (cartridge_with_forms(), 0, 1, "Kaioken"),
        (cartridge_with_forms(), 0, 2, "Super Saiyan"),
        (cartridge_off_the_list(), 0, 0, STORY_FORM),
        (cartridge_with_forms(), 1, 0, "Normal"),
        (cartridge_with_forms(), 1, 1, "Super Saiyan 2"),
        (cartridge_with_gohan_in(0x42, 5, 0x19), 0, 0, NAMEK_FORM),
    ] {
        let mut e = open_slot(&sram);
        for _ in 0..member {
            e.key(Key::R);
        }
        e.key(Key::Up);
        for _ in 0..rights {
            e.key(Key::Right);
        }
        assert_eq!(current(&e).form_name(), form);
        for (lang, table) in &tables {
            let mut list = scene(&e);
            if let Some(table) = table {
                list.map_text(|text| table.get(text));
            }
            assert_right_panel_clear(&list);
            let inside = |left: f32, right: f32, top: f32, bottom: f32| {
                left >= FORM_BAND.x
                    && right <= FORM_BAND.right()
                    && top >= FORM_BAND.y
                    && bottom <= FORM_BAND.bottom()
            };
            let arrows: Vec<f32> = list
                .ops()
                .iter()
                .filter_map(|op| match op {
                    Op::Arrow { x, y, .. } if *y < 200.0 => {
                        assert!(inside(*x, x + 16.0, *y, y + 18.0), "{form} {lang}: arrow {x} {y}");
                        Some(*x)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(arrows.len(), 2, "{form} {lang}");
            let value = boxes(&list)
                .into_iter()
                .find(|b| {
                    b.0 >= super::draw::RIGHT_WINDOW.x && same(f32::midpoint(b.2, b.3), 152.0)
                })
                .unwrap_or_else(|| panic!("{form} {lang}: no value"));
            assert!(inside(value.0, value.1, value.2, value.3), "{form} {lang}: {value:?}");
            // The forms of Task 2 keep their 20 px; only the two too wide for it are at 16 (R11 ①).
            let size = if [NAMEK_FORM, "Super Saiyan 2"].contains(&form) { 16.0 } else { 20.0 };
            assert!(same(value.3 - value.2, size), "{form} {lang}: {value:?}");
            assert!(
                arrows[0] + 16.0 <= value.0 && value.1 <= arrows[1],
                "{form} {lang}: {value:?}"
            );
            let (cursor, _) = panel_cursors(&list)[0];
            assert!(cursor + crate::layout::CURSOR_WIDTH <= arrows[0], "{form} {lang}");
            checked += 1;
        }
    }
    assert_eq!(checked, 21);
}

#[test]
fn the_cursor_of_the_form_row_sits_in_its_band() {
    let mut e = open_slot(&cartridge_with_forms());
    let list = scene(&e);
    assert!(!lights_the_form_band(&list), "the level row when the slot opens");
    assert_eq!(panel_cursors(&list), [(714.0, 242.0 - crate::layout::CURSOR_HEIGHT / 2.0)]);
    e.key(Key::Up);
    let list = scene(&e);
    assert_eq!(panel_cursors(&list), [(877.0, 152.0 - crate::layout::CURSOR_HEIGHT / 2.0)]);
    assert!(lights_the_form_band(&list));
    e.key(Key::Down);
    assert!(!lights_the_form_band(&scene(&e)));
}

#[test]
fn the_hint_line_on_the_form_row_says_what_a_form_changes() {
    let hint = |list: &DrawList| -> Vec<String> {
        panel_runs(list, 610.0, 610.0).into_iter().map(|(_, _, t)| t).collect()
    };
    let mut e = open_slot(&cartridge_with_forms());
    assert_eq!(hint(&scene(&e)), ["HP and KI are filled to the new maximums."]);
    e.key(Key::Up);
    assert_eq!(hint(&scene(&e)), [FORM_HELP]);
    // A notice takes the line.
    e.key(Key::Left);
    assert_eq!(e.notice(), Some(NO_MORE_FORMS));
    assert_eq!(hint(&scene(&e)), [NO_MORE_FORMS]);
    // Whole in both tables: the line is cut at RIGHT_WINDOW.w - 52 (a cut line misses its row in the table).
    let room = super::draw::RIGHT_WINDOW.w - 52.0;
    assert!(drawn_width(FORM_HELP, SMALL_TEXT) <= room);
    let mut e = open_slot(&cartridge_with_forms());
    e.key(Key::Up);
    let mut checked = 0;
    for (name, table) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        let mut list = scene(&e);
        list.map_text(|text| table.get(text));
        let zh = table.get(FORM_HELP).unwrap_or_else(|| panic!("{name}: no row"));
        assert_eq!(hint(&list), std::slice::from_ref(&zh), "{name}");
        assert!(drawn_width(&zh, SMALL_TEXT) <= room, "{name}: {zh:?}");
        checked += 1;
    }
    assert_eq!(checked, 2);
}

/// The summary lines of the write sheet (its 18 px runs), top to bottom.
fn summary(e: &Editor) -> Vec<String> {
    the_sheet(&scene(e), None)
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::Text { text, size, .. } if (*size - 18.0).abs() < 0.01 => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// On the party page of `e`, member `at`: `rights` forms to the right on the form row, a level up when `level`, and a max KI
/// of 9999 (past the editor's own cap, as [`on_the_widest_line`] sets it) when `wide_ki`: Goku's and Vegeta's lines are then
/// too wide for the sheet and their KI takes a line of its own.
fn edit_member(e: &mut Editor, at: usize, rights: usize, level: bool, wide_ki: bool) {
    let session = e.session.as_mut().unwrap();
    session.member = at;
    session.row = Row::Level;
    if rights > 0 {
        e.key(Key::Up);
        assert_eq!(e.session().unwrap().row, Row::Form);
        for _ in 0..rights {
            e.key(Key::Right);
        }
        e.key(Key::Down);
    }
    if level {
        e.key(Key::Right);
    }
    if wide_ki {
        e.session.as_mut().unwrap().members[at].record.set_max_ki(9999);
    }
}

/// The zeni to 999 and an object added to the bag (from the last member, R goes to the bag's first tab).
fn zeni_and_bag(e: &mut Editor) {
    e.change_zeni(879);
    let session = e.session.as_mut().unwrap();
    session.member = session.members.len() - 1;
    session.row = Row::Level;
    e.key(Key::R);
    e.key(Key::X);
    for _ in 0..3 {
        e.key(Key::R);
    }
    e.key(Key::A);
    e.key(Key::B);
}

#[test]
fn the_write_sheet_lists_a_form_change_on_a_line_of_its_own() {
    // The form alone: its line is the member's line.
    let mut e = open_slot(&cartridge_with_forms());
    edit_member(&mut e, 0, 2, false, false);
    e.key(Key::Start);
    assert!(matches!(e.stage(), Stage::Write(_)), "{:?}", e.stage());
    assert_eq!(summary(&e), ["Form: Goku (Normal > Super Saiyan)"]);
    // The form and the level: the party line, then the form's.
    let mut e = open_slot(&cartridge_with_forms());
    edit_member(&mut e, 0, 2, true, false);
    e.key(Key::Start);
    let lines = summary(&e);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("Party: Goku LV 10 > 11 (BP "), "{lines:?}");
    assert_eq!(lines[1], "Form: Goku (Normal > Super Saiyan)");
}

#[test]
fn the_write_sheet_with_forms_keeps_to_four_lines_and_its_count_line_reads_right() {
    type Edit = (usize, bool, bool);
    let tables = [None, Some(zh_tw()), Some(zh_hk())];
    let clear = |e: &Editor| {
        for table in &tables {
            assert_sheet_clear(&the_sheet(&scene(e), table.as_ref()));
        }
    };
    // Goku and Vegeta: form, level and a KI of their own line; Gohan a level; the zeni and the bag. Room for one party line.
    let mut e = open_slot(&cartridge_with_forms());
    edit_member(&mut e, 0, 2, true, true);
    edit_member(&mut e, 1, 0, true, false);
    edit_member(&mut e, 2, 1, true, true);
    zeni_and_bag(&mut e);
    e.key(Key::Start);
    let lines = summary(&e);
    assert!(lines.len() <= 4, "{lines:?}");
    assert_eq!(lines[0], "Party: 3 members changed", "{lines:?}");
    clear(&e);
    // The four counts. Each case: (the edits of Goku, Gohan and Vegeta as (rights, level, wide KI), the zeni and the bag,
    // the lines expected).
    let none: Edit = (0, false, false);
    let cases: [([Edit; 3], bool, &str, usize); 4] = [
        // Goku's two lines and Gohan's take the four: Vegeta is counted.
        (
            [(2, true, false), (0, true, false), (1, true, false)],
            false,
            "Party: 1 more member changed",
            4,
        ),
        // Goku's three lines, then the count of Gohan and Vegeta.
        (
            [(2, true, true), (0, true, false), (0, true, false)],
            false,
            "Party: 2 more members changed",
            4,
        ),
        // Room for two party lines and Goku needs three: only the count.
        ([(2, true, true), none, none], true, "Party: 1 member changed", 3),
        ([(2, true, true), none, (1, false, false)], true, "Party: 2 members changed", 3),
    ];
    let mut checked = 0;
    for (edits, zeni_bag, count, total) in cases {
        let mut e = open_slot(&cartridge_with_forms());
        for (at, (rights, level, wide_ki)) in edits.into_iter().enumerate() {
            if (rights, level, wide_ki) != none {
                edit_member(&mut e, at, rights, level, wide_ki);
            }
        }
        if zeni_bag {
            zeni_and_bag(&mut e);
        }
        e.key(Key::Start);
        assert!(matches!(e.stage(), Stage::Write(_)), "{count}: {:?}", e.stage());
        let lines = summary(&e);
        assert_eq!(lines.len(), total, "{count}: {lines:?}");
        assert!(lines.contains(&count.to_owned()), "{count}: {lines:?}");
        if !zeni_bag {
            assert_eq!(lines[lines.len() - 1], count, "the count closes the party lines");
            assert!(lines[0].starts_with("Party: Goku LV 10 > 11 (BP "), "{lines:?}");
            assert!(lines.contains(&"Form: Goku (Normal > Super Saiyan)".to_owned()), "{lines:?}");
        } else {
            assert_eq!(lines[0], count, "{lines:?}");
        }
        clear(&e);
        checked += 1;
    }
    assert_eq!(checked, 4);
}

// ---- Forms: Gohan (Task 6) ----

#[test]
fn gohans_namek_unit_is_first_kept_and_shown_by_its_own_name() {
    // 42, which the story sets on Namek: shown as Normal (Namek), not as a story form, and kept as any unit off the list is.
    let sram = cartridge_with_gohan_in(0x42, 5, 0x19);
    let mut e = open_slot(&sram);
    let opened = current(&e).opened;
    assert_eq!((current(&e).id, opened.unit_id()), (1, 0x42));
    assert_eq!((current(&e).form_name(), current(&e).opened_form_name()), (NAMEK_FORM, NAMEK_FORM));
    assert!(!current(&e).form_preview());
    // Only the level: the unit, the class and the defence are written back as they were.
    e.key(Key::Right);
    assert!(!current(&e).form_changed());
    let (_, slot) = write_out(&mut e);
    let written = slot.record(1).unwrap();
    assert_eq!(written.level(), opened.level() + 1);
    assert_eq!(form_bytes(&written), (0x42, 5, 0x19));
    // The form row: 42 first, then Normal and Super Saiyan 2; Left goes back to 42 as opened, and stops there.
    let mut e = open_slot(&sram);
    e.key(Key::Up);
    assert_eq!(e.session().unwrap().row, Row::Form);
    e.key(Key::Left);
    assert_eq!(current(&e).record, opened);
    assert_eq!(e.notice(), Some(NO_MORE_FORMS));
    e.key(Key::Right);
    assert_eq!(form_bytes(&current(&e).record), (0x09, 2, 0x1E));
    assert_eq!(current(&e).form_name(), "Normal");
    e.key(Key::Right);
    assert_eq!(form_bytes(&current(&e).record), (0x3F, 6, 0x1E));
    assert_eq!(current(&e).form_name(), "Super Saiyan 2");
    assert_eq!(current(&e).opened_form_name(), NAMEK_FORM);
    e.key(Key::Y);
    assert_eq!(current(&e).record, opened, "Y: back to 42 as it was");
    assert!(!e.changed());
    // Only Gohan's 42 has the name: Goku or Vegeta in 42 is a story form.
    let mut goku = form_record(0, 10, 1000, 1);
    goku.set_unit_id(0x42);
    let e = open_slot(&cartridge_with_records(&[goku]));
    assert_eq!(current(&e).form_name(), STORY_FORM);
}

#[test]
fn gohan_takes_super_saiyan_2_with_its_class_and_the_fixed_defence() {
    let mut e = open_slot(&cartridge_with_forms());
    e.key(Key::R);
    assert_eq!(current(&e).id, 1);
    let before = current(&e).opened;
    e.key(Key::Up);
    e.key(Key::Right);
    assert!(current(&e).form_preview() && current(&e).form_only());
    e.key(Key::Right);
    assert_eq!(e.notice(), Some(NO_MORE_FORMS), "3F is the last");
    let (_, slot) = write_out(&mut e);
    let written = slot.record(1).unwrap();
    // The class of 3F (6) and the defence of the normal Gohan (1E), not the ROM's 0.
    assert_eq!(form_bytes(&written), (0x3F, 6, 0x1E));
    for at in (0..written.0.len()).filter(|at| ![1, CLASS_AT, DEFENCE_AT].contains(at)) {
        assert_eq!(written.0[at], before.0[at], "byte {at:#04x}");
    }
    assert!(matches!(e.cards()[0], Card::Game { cheats: true, .. }), "the CHEATS mark");
}

/// The note under Gohan's form and the hint line, on the form row of the editor `e`.
fn gohans_lines(list: &DrawList) -> (String, String) {
    let note = panel_runs(list, 180.0, 180.0).into_iter().map(|(_, _, t)| t).collect::<Vec<_>>();
    let hint = panel_runs(list, 610.0, 610.0).into_iter().map(|(_, _, t)| t).collect::<Vec<_>>();
    assert_eq!((note.len(), hint.len()), (1, 1), "{note:?} {hint:?}");
    (note[0].clone(), hint[0].clone())
}

#[test]
fn super_saiyan_2_is_marked_a_preview_under_the_form_and_on_the_hint_line() {
    // Each case: Gohan opened in a unit, so many steps on the form row (Right, or Left when below 0), the form, the note.
    let cases = [
        (0x09, 0_i32, "Normal", "Form".to_owned()),
        (0x09, 1, "Super Saiyan 2", "was Normal, preview".to_owned()),
        (0x3F, 0, "Super Saiyan 2", "Form, preview".to_owned()),
        (0x3F, -1, "Normal", "was Super Saiyan 2".to_owned()),
        (0x42, 0, NAMEK_FORM, "Form".to_owned()),
        (0x42, 1, "Normal", format!("was {NAMEK_FORM}")),
        // "was Normal (Namek), preview" is wider than the band: the mark alone.
        (0x42, 2, "Super Saiyan 2", "Preview".to_owned()),
        (0x01, 0, STORY_FORM, "Form".to_owned()),
        // "was Story form, preview" likewise.
        (0x01, 2, "Super Saiyan 2", "Preview".to_owned()),
    ];
    let room = super::draw::RIGHT_WINDOW.w - 52.0;
    let note_room = FORM_BAND.right() - 906.0;
    let tables = [("en", None), ("zh-tw", Some(zh_tw())), ("zh-hk", Some(zh_hk()))];
    let mut checked = 0;
    for (unit, rights, form, note) in cases {
        let class = if unit == 0x3F { 6 } else { 2 };
        let mut e = open_slot(&cartridge_with_gohan_in(unit, class, 0x1E));
        e.key(Key::Up);
        for _ in 0..rights.unsigned_abs() {
            e.key(if rights < 0 { Key::Left } else { Key::Right });
        }
        assert_eq!(current(&e).form_name(), form, "{unit:#04x} {rights}");
        let preview = form == "Super Saiyan 2";
        let (drawn, hint) = gohans_lines(&scene(&e));
        assert_eq!(drawn, note, "{unit:#04x} {rights}");
        assert_eq!(hint, if preview { PREVIEW_HELP } else { FORM_HELP }, "{unit:#04x} {rights}");
        // Whole and inside the band and the hint line in English and in both tables.
        for (lang, table) in &tables {
            let mut list = scene(&e);
            if let Some(table) = table {
                list.map_text(|text| table.get(text));
            }
            assert_right_panel_clear(&list);
            let (note, hint) = gohans_lines(&list);
            assert!(drawn_width(&note, SMALL_TEXT) <= note_room, "{lang}: {note:?}");
            assert!(drawn_width(&hint, SMALL_TEXT) <= room, "{lang}: {hint:?}");
            if let Some(table) = table {
                assert!(table.get(&drawn).is_some(), "{lang}: no row for {drawn:?}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 27);
    // A notice takes the hint line, as on any form.
    let mut e = open_slot(&cartridge_with_gohan_in(0x3F, 6, 0x1E));
    e.key(Key::Up);
    e.key(Key::Right);
    assert_eq!(e.notice(), Some(NO_MORE_FORMS));
    assert_eq!(gohans_lines(&scene(&e)).1, NO_MORE_FORMS);
    // Off the form row, the level row's hint.
    let mut e = open_slot(&cartridge_with_gohan_in(0x3F, 6, 0x1E));
    assert_eq!(gohans_lines(&scene(&e)).1, "HP and KI are filled to the new maximums.");
    e.key(Key::Up);
    assert_eq!(gohans_lines(&scene(&e)).1, PREVIEW_HELP);
}

#[test]
fn both_tables_have_gohans_forms_and_the_preview_rows() {
    // Hong Kong's table swaps 超級賽亞人 for 超級撒亞人 and 那美克星 for 娜美星 (hk_names.tsv), nothing else.
    for (name, table, ssj2, namek) in [
        ("zh-tw", zh_tw(), "超級賽亞人2", "一般（那美克星）"),
        ("zh-hk", zh_hk(), "超級撒亞人2", "一般（娜美星）"),
    ] {
        let t = |s: &str| table.get(s).unwrap_or_else(|| panic!("{name}: no row for {s:?}"));
        assert_eq!(t("Super Saiyan 2"), ssj2, "{name}");
        assert_eq!(t(NAMEK_FORM), namek, "{name}");
        assert_eq!(t(PREVIEW_HELP), "預覽：戰鬥圖與強弱還在調整。", "{name}");
        assert_eq!(t("Form, preview"), "型態，預覽", "{name}");
        assert_eq!(t("was Normal, preview"), "原為 一般，預覽", "{name}");
        assert_eq!(t("Preview"), "預覽", "{name}");
        assert_eq!(t("was Normal (Namek)"), format!("原為 {namek}"), "{name}");
        assert_eq!(t("was Super Saiyan 2"), format!("原為 {ssj2}"), "{name}");
        assert_eq!(
            t("Form: Gohan (Normal (Namek) > Super Saiyan 2)"),
            format!("型態：Gohan（{namek} > {ssj2}）"),
            "{name}"
        );
        assert_eq!(
            t("Form: Gohan (Super Saiyan 2 > Normal)"),
            format!("型態：Gohan（{ssj2} > 一般）"),
            "{name}"
        );
        // The rows before them still read as they did.
        assert_eq!(t("was Story form"), "原為 劇情型態", "{name}");
        assert_eq!(t("Super Saiyan"), ssj2.strip_suffix('2').unwrap(), "{name}");
    }
}

#[test]
fn the_write_sheet_lists_gohans_form_and_stays_clear_in_both_tables() {
    let tables = [None, Some(zh_tw()), Some(zh_hk())];
    // Gohan from 42 to Super Saiyan 2, alone: his line is the form's.
    let mut e = open_slot(&cartridge_with_gohan_in(0x42, 5, 0x19));
    edit_member(&mut e, 0, 2, false, false);
    e.key(Key::Start);
    assert_eq!(summary(&e), [format!("Form: Gohan ({NAMEK_FORM} > Super Saiyan 2)")]);
    for table in &tables {
        assert_sheet_clear(&the_sheet(&scene(&e), table.as_ref()));
    }
    // Goku, Gohan and Vegeta: form, level and a KI of their own line each, the zeni and the bag: the count closes the sheet.
    let mut e = open_slot(&cartridge_with_forms());
    edit_member(&mut e, 0, 2, true, true);
    edit_member(&mut e, 1, 1, true, true);
    edit_member(&mut e, 2, 1, true, true);
    zeni_and_bag(&mut e);
    e.key(Key::Start);
    let lines = summary(&e);
    assert!(lines.len() <= 4, "{lines:?}");
    assert_eq!(lines[0], "Party: 3 members changed", "{lines:?}");
    // Gohan's form and level, the rest unchanged: his party line, then the form's.
    let mut e = open_slot(&cartridge_with_forms());
    edit_member(&mut e, 1, 1, true, false);
    e.key(Key::Start);
    let lines = summary(&e);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("Party: Gohan LV 20 > 21 (BP "), "{lines:?}");
    assert_eq!(lines[1], "Form: Gohan (Normal > Super Saiyan 2)");
    let mut checked = 0;
    for table in &tables {
        assert_sheet_clear(&the_sheet(&scene(&e), table.as_ref()));
        checked += 1;
    }
    assert_eq!(checked, 3);
    // Translated whole: no English run left.
    for (name, table) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        let (runs, english) = zh_tw_runs(scene(&e), &table);
        assert!(english.is_empty(), "{name}: still English {english:?} in {runs:?}");
    }
}

#[test]
fn with_both_tables_gohans_form_row_keeps_no_english_run() {
    let mut checked = 0;
    for (name, table) in [("zh-tw", zh_tw()), ("zh-hk", zh_hk())] {
        for (unit, rights) in [(0x09, 1), (0x42, 0), (0x42, 1), (0x42, 2), (0x3F, 0)] {
            let class = if unit == 0x3F { 6 } else { 2 };
            let mut e = open_slot(&cartridge_with_gohan_in(unit, class, 0x1E));
            e.key(Key::Up);
            for _ in 0..rights {
                e.key(Key::Right);
            }
            let (runs, english) = zh_tw_runs(scene(&e), &table);
            assert!(
                english.is_empty(),
                "{name} {unit:#04x} {rights}: still English {english:?} in {runs:?}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 10);
}
