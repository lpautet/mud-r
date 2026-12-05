/* ************************************************************************
 *   File: mobact.rs                                     Part of CircleMUD *
 *  Usage: Functions for generating intelligent (?) behavior in mobiles    *
 *                                                                         *
 *  All rights reserved.  See license.doc for complete information.        *
 *                                                                         *
 *  Copyright (C) 1993, 94 by the Trustees of the Johns Hopkins University *
 *  CircleMUD is based on DikuMUD, Copyright (C) 1990, 1991.               *
 *  Rust port Copyright (C) 2023 - 2025 Laurent Pautet                     *
 ************************************************************************ */

use log::error;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::act_movement::perform_move;
use crate::act_social::do_action;
use crate::depot::{CharDepot, CharId, ObjDepot, TextDepot};
use crate::handler::obj_to_char;
use crate::interpreter::find_command;
use crate::spells::TYPE_UNDEFINED;
use crate::structs::{
    AffectFlags, CharData, MeRef, Position, PrefFlags, RoomFlags, MOB_AGGRESSIVE, MOB_AGGR_EVIL,
    MOB_AGGR_GOOD, MOB_AGGR_NEUTRAL, MOB_HELPER, MOB_MEMORY, MOB_SCAVENGER, MOB_SENTINEL, MOB_SPEC,
    MOB_STAY_ZONE, MOB_WIMPY, NUM_OF_DIRS,
};
use crate::util::{can_get_obj, can_see, num_followers_charmed, rand_number, stop_follower};
use crate::VictimRef;
use crate::{act, Game, DB, TO_ROOM};

#[cfg(test)]
thread_local! {
    static CONTROL_ROLLS: std::cell::RefCell<Option<std::collections::VecDeque<u32>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_control_rolls<T>(rolls: &[u32], f: impl FnOnce() -> T) -> T {
    struct ResetRolls;
    impl Drop for ResetRolls {
        fn drop(&mut self) {
            CONTROL_ROLLS.with(|value| *value.borrow_mut() = None);
        }
    }
    CONTROL_ROLLS.with(|value| {
        let mut value = value.borrow_mut();
        assert!(value.is_none());
        *value = Some(rolls.iter().copied().collect());
    });
    let _reset = ResetRolls;
    let result = f();
    CONTROL_ROLLS.with(|value| {
        assert!(
            value.borrow().as_ref().unwrap().is_empty(),
            "control rolls were not used"
        )
    });
    result
}

fn control_roll(from: u32, to: u32) -> u32 {
    #[cfg(test)]
    if let Some(roll) = CONTROL_ROLLS.with(|value| {
        value
            .borrow_mut()
            .as_mut()
            .map(|rolls| rolls.pop_front().expect("missing control roll"))
    }) {
        assert!((from..=to).contains(&roll));
        return roll;
    }
    rand_number(from, to)
}

#[cfg(test)]
thread_local! {
    static ACTIVITY_ROLLS: std::cell::RefCell<Option<std::collections::VecDeque<u32>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_activity_rolls<T>(rolls: &[u32], f: impl FnOnce() -> T) -> T {
    struct ResetRolls;
    impl Drop for ResetRolls {
        fn drop(&mut self) {
            ACTIVITY_ROLLS.with(|value| *value.borrow_mut() = None);
        }
    }
    ACTIVITY_ROLLS.with(|value| {
        let mut value = value.borrow_mut();
        assert!(value.is_none());
        *value = Some(rolls.iter().copied().collect());
    });
    let _reset = ResetRolls;
    let result = f();
    ACTIVITY_ROLLS.with(|value| {
        assert!(
            value.borrow().as_ref().unwrap().is_empty(),
            "activity rolls were not used"
        )
    });
    result
}

fn activity_roll(from: u32, to: u32) -> u32 {
    #[cfg(test)]
    if let Some(roll) = ACTIVITY_ROLLS.with(|value| {
        value
            .borrow_mut()
            .as_mut()
            .map(|rolls| rolls.pop_front().expect("missing activity roll"))
    }) {
        assert!((from..=to).contains(&roll));
        return roll;
    }
    rand_number(from, to)
}

impl Game {
    pub fn mobile_activity(
        &mut self,
        chars: &mut CharDepot,
        db: &mut DB,
        texts: &mut TextDepot,
        objs: &mut ObjDepot,
    ) {
        for &chid in &db.character_list.clone() {
            let ch = chars.get(chid);
            if !db.is_mob(ch) {
                continue;
            }
            /* Examine call for special procedure */
            if ch.mob_flagged(MOB_SPEC) && !db.no_specials {
                if db.mob_index[ch.get_mob_rnum() as usize].func.is_none() {
                    let ch = chars.get_mut(chid);
                    ch.remove_mob_flags_bit(MOB_SPEC);
                    let ch = chars.get(chid);
                    error!(
                        "SYSERR: {} (#{}): Attempting to call non-existing mob function.",
                        ch.get_name(),
                        db.get_mob_vnum(ch)
                    );
                } else if let Some(func) = db.mob_index[ch.get_mob_rnum() as usize].func {
                    if func(self, chars, db, texts, objs, chid, MeRef::Char(chid), 0, "") {
                        continue; /* go to next char */
                    }
                }
            }

            /* If the mob has no specproc, do the default actions */
            let ch = chars.get(chid);
            if ch.fighting_id().is_some() || !ch.awake() {
                continue;
            }

            /* Scavenger (picking up objects) */
            if ch.mob_flagged(MOB_SCAVENGER)
                && !db.world[ch.in_room() as usize].contents.is_empty()
                && activity_roll(0, 10) == 0
            {
                let mut max = 1;
                let mut best_obj_id = None;
                {
                    for &oid in db.world[ch.in_room() as usize].contents.iter().rev() {
                        let obj = objs.get(oid);
                        if can_get_obj(&self.descriptors, chars, db, ch, obj)
                            && obj.get_obj_cost() > max
                        {
                            best_obj_id = Some(oid);
                            max = obj.get_obj_cost();
                        }
                    }
                }
                if let Some(best_obj_id) = best_obj_id {
                    let best_obj = objs.get_mut(best_obj_id);
                    db.obj_from_room(best_obj);
                    obj_to_char(best_obj, chars.get_mut(chid));
                    let ch = chars.get(chid);
                    let best_obj = objs.get(best_obj_id);
                    act(
                        &mut self.descriptors,
                        chars,
                        db,
                        "$n gets $p.",
                        false,
                        Some(ch),
                        Some(best_obj),
                        None,
                        TO_ROOM,
                    );
                }
            }

            /* Mob Movement */
            let door = activity_roll(0, 18);
            let ch = chars.get(chid);
            if door < NUM_OF_DIRS as u32 {
                if let Some(exit) = db.exit(ch, door as usize) {
                    if !ch.mob_flagged(MOB_SENTINEL)
                        && ch.get_pos() == Position::Standing
                        && db.can_go(ch, door as usize)
                        && !db.room_flagged(exit.to_room, RoomFlags::NOMOB | RoomFlags::DEATH)
                        && (!ch.mob_flagged(MOB_STAY_ZONE)
                            || db.world[exit.to_room as usize].zone
                                == db.world[ch.in_room() as usize].zone)
                    {
                        perform_move(self, db, chars, texts, objs, chid, door as i32, true);
                    }
                }
            }

            /* Aggressive Mobs */
            let ch = chars.get(chid);
            if ch.mob_flagged(MOB_AGGRESSIVE | MOB_AGGR_EVIL | MOB_AGGR_NEUTRAL | MOB_AGGR_GOOD) {
                let mut found = false;
                for vict_id in db.world[ch.in_room() as usize].peoples.clone() {
                    let vict = chars.get(vict_id);
                    if found {
                        break;
                    }
                    let ch = chars.get(chid);
                    if vict.is_npc()
                        || !can_see(&self.descriptors, chars, db, ch, vict)
                        || vict.prf_flagged(PrefFlags::NOHASSLE)
                    {
                        continue;
                    }

                    if ch.mob_flagged(MOB_WIMPY) && vict.awake() {
                        continue;
                    }

                    if ch.mob_flagged(MOB_AGGRESSIVE)
                        || (ch.mob_flagged(MOB_AGGR_EVIL) && vict.is_evil())
                        || (ch.mob_flagged(MOB_AGGR_NEUTRAL) && vict.is_neutral())
                        || (ch.mob_flagged(MOB_AGGR_GOOD) && vict.is_good())
                    {
                        /* Can a master successfully control the charmed monster? */
                        let master_id = ch.master;
                        if self.aggressive_mob_on_a_leash(
                            chars, db, texts, objs, chid, master_id, vict_id,
                        ) {
                            continue;
                        }
                        self.hit(chars, db, texts, objs, chid, vict_id, TYPE_UNDEFINED);
                        found = true;
                    }
                }
            }

            /* Mob Memory */
            let ch = chars.get(chid);
            if ch.mob_flagged(MOB_MEMORY) && !ch.memory().is_empty() {
                let mut found = false;
                for vict_id in db.world[ch.in_room() as usize].peoples.clone() {
                    let vict = chars.get(vict_id);
                    if found {
                        break;
                    }
                    let ch = chars.get(chid);
                    if vict.is_npc()
                        || !can_see(&self.descriptors, chars, db, ch, vict)
                        || vict.prf_flagged(PrefFlags::NOHASSLE)
                    {
                        continue;
                    }
                    for id in ch.memory().clone() {
                        let vict = chars.get(vict_id);
                        if id != vict.get_idnum() {
                            continue;
                        }

                        /* Can a master successfully control the charmed monster? */
                        let ch = chars.get(chid);
                        let master_id = ch.master;
                        if self.aggressive_mob_on_a_leash(
                            chars, db, texts, objs, chid, master_id, vict_id,
                        ) {
                            continue;
                        }
                        let ch = chars.get(chid);
                        found = true;
                        act(
                            &mut self.descriptors,
                            chars,
                            db,
                            "'Hey!  You're the fiend that attacked me!!!', exclaims $n.",
                            false,
                            Some(ch),
                            None,
                            None,
                            TO_ROOM,
                        );
                        self.hit(chars, db, texts, objs, chid, vict_id, TYPE_UNDEFINED);
                    }
                }
            }

            /*
             * Charmed Mob Rebellion
             *
             * In order to rebel, there need to be more charmed monsters
             * than the person can feasibly control at a time.  Then the
             * mobiles have a chance based on the charisma of their leader.
             *
             * 1-4 = 0, 5-7 = 1, 8-10 = 2, 11-13 = 3, 14-16 = 4, 17-19 = 5, etc.
             */
            let ch = chars.get(chid);
            if let Some(master_id) = ch.master {
                if ch.aff_flagged(AffectFlags::CHARM)
                    && num_followers_charmed(chars, master_id)
                        > ((chars.get(master_id).get_cha() - 2) / 3) as i32
                    && !self.aggressive_mob_on_a_leash(
                        chars,
                        db,
                        texts,
                        objs,
                        chid,
                        Some(master_id),
                        master_id,
                    )
                {
                    let ch = chars.get(chid);
                    if can_see(&self.descriptors, chars, db, ch, chars.get(master_id))
                        && !chars.get(master_id).prf_flagged(PrefFlags::NOHASSLE)
                    {
                        let victim_id = master_id;
                        self.hit(chars, db, texts, objs, chid, victim_id, TYPE_UNDEFINED);
                    }
                    stop_follower(&mut self.descriptors, chars, db, objs, chid);
                }
            }

            /* Helper Mobs */
            let ch = chars.get(chid);
            if ch.mob_flagged(MOB_HELPER)
                && !ch.aff_flagged(AffectFlags::BLIND | AffectFlags::CHARM)
            {
                let mut found = false;
                for vict_id in db.world[ch.in_room() as usize].peoples.clone() {
                    let vict = chars.get(vict_id);
                    if found {
                        break;
                    }
                    if vict_id == chid || !vict.is_npc() {
                        continue;
                    }
                    let Some(fighting_id) = vict.fighting_id() else {
                        continue;
                    };
                    if chars.get(fighting_id).is_npc() || chid == fighting_id {
                        continue;
                    }
                    let ch = chars.get(chid);
                    let vict = chars.get(vict_id);

                    act(
                        &mut self.descriptors,
                        chars,
                        db,
                        "$n jumps to the aid of $N!",
                        false,
                        Some(ch),
                        None,
                        Some(VictimRef::Char(vict)),
                        TO_ROOM,
                    );
                    self.hit(chars, db, texts, objs, chid, fighting_id, TYPE_UNDEFINED);
                    found = true;
                }
            }

            /* Add new mobile actions here */
        } /* end for() */
    }
}

/* Mob Memory Routines */

/* make ch remember victim */

pub fn remember(chars: &mut CharDepot, chid: CharId, victim_id: CharId) {
    let ch = chars.get(chid);
    let victim = chars.get(victim_id);
    if !ch.is_npc() || victim.is_npc() || victim.prf_flagged(PrefFlags::NOHASSLE) {
        return;
    }
    let victim_idnum = victim.get_idnum();
    let ch = chars.get_mut(chid);
    if !ch.memory().contains(&victim_idnum) {
        ch.mob_specials.memory.push(victim_idnum);
    }
}

/* make ch forget victim */
pub fn forget(chars: &mut CharDepot, chid: CharId, victim_id: CharId) {
    let victim = chars.get(victim_id);
    let victim_idnum = victim.get_idnum();
    let ch = chars.get_mut(chid);

    ch.mob_specials.memory.retain(|id| *id != victim_idnum);
}

impl CharData {
    /* erase ch's memory */
    pub fn clear_memory(&mut self) {
        self.mob_specials.memory.clear();
    }
}

/*
 * An aggressive mobile wants to attack something.  If
 * they're under the influence of mind altering PC, then
 * see if their master can talk them out of it, eye them
 * down, or otherwise intimidate the slave.
 */
impl Game {
    #[allow(clippy::too_many_arguments)]
    fn aggressive_mob_on_a_leash(
        &mut self,
        chars: &mut CharDepot,
        db: &mut DB,
        texts: &mut TextDepot,
        objs: &mut ObjDepot,
        slave_id: CharId,
        master_id: Option<CharId>,
        attack_id: CharId,
    ) -> bool {
        let snarl_cmd: AtomicUsize = AtomicUsize::new(0);
        let slave = chars.get(slave_id);
        let Some(master_id) = master_id else {
            return false;
        };
        if !slave.aff_flagged(AffectFlags::CHARM) {
            return false;
        }
        let master = chars.get(master_id);
        let attack = chars.get(attack_id);

        if snarl_cmd.load(Ordering::Acquire) == 0 {
            snarl_cmd.store(
                find_command("snarl").expect("No snarl command"),
                Ordering::Release,
            )
        }

        /* Sit. Down boy! HEEEEeeeel! */
        let dieroll = control_roll(1, 20);
        if dieroll != 1
            && (dieroll == 20
                || (dieroll as i32) > 10 - master.get_cha() as i32 + slave.get_int() as i32)
        {
            if control_roll(0, 3) == 0 {
                let victbuf = attack.get_name();

                do_action(
                    self,
                    db,
                    chars,
                    texts,
                    objs,
                    slave_id,
                    &victbuf.clone(),
                    snarl_cmd.load(Ordering::Relaxed),
                    0,
                );
            }

            /* Success! But for how long? Hehe. */
            return true;
        }

        /* So sorry, now you're a player killer... Tsk tsk. */
        false
    }
}
