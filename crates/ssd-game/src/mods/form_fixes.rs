//! The data fixes of the forms (v1.1): rows of the original's data that the Enhanced mode corrects without a pack. Like the
//! story fix of Piccolo's return ([`super::progression`]), each hook acts with no pack in the image; Classic never installs the
//! redirectors ([`super::install`]), so a Classic run is the original's.
//!
//! **Gohan's Super Saiyan 2** (unit `$3F`): its `unit_stats` row (`02:B214`, 14 bytes a row) has a defence factor (byte 9) of 0,
//! where the normal Gohan (`$09`) has 30 (`$1E`). The map set-up's copy (`06:E8EE`, called from `06:E85C` at every load of a save
//! and at the end of every battle) puts byte 9 of each member's row into the party record's `+17`, and the damage an enemy deals
//! divides by it: with 0 the first hit saturates at 16 777 215 and knocks him out (`docs/re/data/battle.md`, "The defence factor
//! of unit `$3F`"). The fix gives `$3F` the normal Gohan's factor at that copy ([`DEFENCE_COPY_KEY`]); every other unit gets
//! its row's byte, as in the original.
//!
//! The other readers of byte 9 (Task 6A, a scan of the whole ROM) are not hooked: none of them reads the row of `$3F` in the
//! game. `03:B258` (in `03:B203`, a new member's record) reads the unit `00:8AD6` has just written, the character's base unit
//! (`$09` for Gohan); `03:8673` (in the form builder `03:85F0`) has `$3F` in its table for character 1, but its two callers
//! (`03:86C1`, the last fight, and `03:D1B6`, effect `$66`) pass characters 0 and 2 only; `03:BD39` (`03:BCF2`) is called for
//! units `$23` and `$24` only; `00:8ABB` (`00:8A69`) builds characters 8 and up; `01:F75F` builds the enemy's records. A hook
//! would go on one of them if a path to `$3F` is found there.

use ssd_oracle::{Ctx, HookAction, HookEntry, HookMode, ReturnKind};

/// `06:E909`: the `LDA $02B21D,X` of the map set-up's copy (`06:E8EE`), byte 9 of the member's unit row (`X` = unit * 14, from
/// the multiplier), with an 8-bit accumulator; the `STA $0B17,Y` after it writes the record's `+17`.
pub(super) const DEFENCE_COPY_KEY: u32 = 0x06_E909;
/// The length of that load (`LDA long,X`).
const LOAD_LONG_LEN: u32 = 4;
/// The length of a `unit_stats` row: `X` at the load is the unit times this.
const UNIT_ROW: u16 = 14;
/// Gohan's Super Saiyan 2.
const SUPER_SAIYAN_2_GOHAN: u8 = 0x3F;
/// The defence factor the fix gives `$3F`: the normal Gohan's (`$09`'s byte 9). The row of `$3F` in the ROM has 0: loaded, he
/// is knocked out by the first hit (`docs/re/data/battle.md`).
const NORMAL_GOHAN_DEFENCE: u8 = 0x1E;

/// The defence factor the copy gives the row `X` indexes, when the fix replaces the ROM's: `$3F`'s row only.
fn fixed_defence(x: u16) -> Option<u8> {
    (x == u16::from(SUPER_SAIYAN_2_GOHAN) * UNIT_ROW).then_some(NORMAL_GOHAN_DEFENCE)
}

/// `06:E909`, `LDA $02B21D,X` (A 8-bit): for the row of `$3F`, A is the normal Gohan's factor, which the store after it writes
/// into `+17`, and the original goes on after the load; for any other row the original's load runs.
fn defence_copy(ctx: &mut Ctx<'_>) {
    let Some(factor) = fixed_defence(ctx.x()) else {
        return ctx.resume_at(DEFENCE_COPY_KEY);
    };
    ctx.set_al(factor);
    ctx.set_nz8(factor);
    ctx.resume_at(DEFENCE_COPY_KEY + LOAD_LONG_LEN);
}

/// The hook entries of the forms' fixes, all `Patch`, costing nothing.
pub(super) fn hook_entries() -> Vec<HookEntry> {
    vec![HookEntry {
        name: "mod_form_gohan_defence".to_owned(),
        key: DEFENCE_COPY_KEY,
        mode: HookMode::Patch,
        action: HookAction::Routine { func: defence_copy, ret: ReturnKind::Rtl },
        // The load is read with an 8-bit accumulator (`06:E8F4` is `AND #$40`, two bytes): the hook runs only then.
        entry_m8: Some(true),
        entry_x8: None,
        flags_mask: 0,
        verify_sample: 1,
        cycles: Some(0),
        bound: None,
        budget_frames: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_are_the_instructions_6a_named() {
        let entries = hook_entries();
        let keys: Vec<u32> = entries.iter().map(|entry| entry.key).collect();
        assert_eq!(keys, [0x06_E909], "the only reader of byte 9 that reads the row of $3F");
        assert_eq!(DEFENCE_COPY_KEY + LOAD_LONG_LEN, 0x06_E90D, "the STA $0B17,Y");
        let cheats = crate::cheats::entry_points();
        for entry in &entries {
            assert!(!cheats.contains(&entry.key), "{} is a cheat's key", entry.name);
            assert_eq!(entry.mode, HookMode::Patch, "{}", entry.name);
            assert_eq!(entry.cycles, Some(0), "{}", entry.name);
            assert_eq!(entry.entry_m8, Some(true), "{}", entry.name);
        }
    }

    #[test]
    fn only_the_row_of_3f_gets_the_normal_gohans_factor() {
        let mut fixed = 0;
        for unit in 0..=255_u16 {
            let expected = (unit == 0x3F).then_some(0x1E);
            assert_eq!(fixed_defence(unit * 14), expected, "unit {unit:02X}");
            fixed += usize::from(expected.is_some());
        }
        assert_eq!(fixed, 1);
        // An index that is not a row's start is not $3F's row.
        assert_eq!(fixed_defence(0x3F * 14 + 1), None);
    }
}
