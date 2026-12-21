//! Draws a 1.8.9 mob with everything it wears, holds and carries.

use mako_render::entities::EntityMesh;
use mako_render::mob_model::{Grip, MobInstance, MobKind, holds_items, wears_head_items};
use mako_render::{Armour, HeadItem};
use mako_world::{BlockState, EQUIPMENT_SLOTS, SLOT_HELD, Worn};

use crate::gear;
use crate::items::ItemIcons;

pub const PUMPKIN: u16 = 86;
const POPPY: u16 = 38;
const RED_MUSHROOM: u16 = 40;
const CHEST: u16 = 54;
const ENDER_CHEST: u16 = 130;
const TRAPPED_CHEST: u16 = 146;
const BOW: u16 = 261;
const FISHING_ROD: u16 = 346;
const CARROT_ON_A_STICK: u16 = 398;

fn grip(item: u16) -> Grip {
    match item {
        CHEST | TRAPPED_CHEST | ENDER_CHEST => Grip::Block,
        BOW => Grip::Bow,
        FISHING_ROD | CARROT_ON_A_STICK => Grip::Rod,
        // Tools and swords, stick, bone and blaze rod.
        256..=258 | 267..=280 | 283..=286 | 290..=294 | 352 | 369 => Grip::Tool,
        _ => Grip::Flat,
    }
}

pub fn draw(
    mesh: &mut EntityMesh,
    mob: &MobInstance,
    equipment: &[Option<Worn>; EQUIPMENT_SLOTS],
    icons: &ItemIcons,
) {
    let mob = &MobInstance {
        holding: equipment[SLOT_HELD].is_some(),
        ..*mob
    };
    let block = |id: u16, meta: u8| icons.block_model(BlockState(id << 4 | u16::from(meta)));
    mesh.mob(mob);
    if let Some(worn) = &equipment[SLOT_HELD]
        && let Some(held) = icons.held(worn)
    {
        mesh.mob_held(mob, &held, grip(worn.item));
    }
    if mob.rose > 0.0
        && let Some(held) = block(POPPY, 0)
    {
        mesh.mob_rose(mob, &held);
    }
    if mob.kind == MobKind::Mooshroom
        && !mob.look.invisible
        && let Some(held) = block(RED_MUSHROOM, 0)
    {
        mesh.mob_mushrooms(mob, &held);
    }
    let pumpkin = Worn::plain(PUMPKIN);
    let crown = if mob.kind == MobKind::Snowman {
        let held = icons.held(&pumpkin);
        held.filter(|_| !mob.look.invisible)
            .map(|held| HeadItem { held, skull: false })
    } else {
        gear::head_item(icons, equipment).filter(|_| wears_head_items(mob.kind))
    };
    if holds_items(mob.kind) {
        let after_item = mob.holding || crown.as_ref().is_some_and(|crown| !crown.skull);
        let armour: [Option<Armour>; _] = gear::armour_from(equipment);
        if armour.iter().any(Option::is_some) {
            mesh.mob_armour(mob, &armour, after_item);
        }
    }
    if let Some(crown) = crown {
        mesh.mob_crown(mob, &crown);
    }
    if mob.kind == MobKind::Enderman
        && mob.look.carried != 0
        && let Some(held) = block(mob.look.carried, mob.look.carried_meta)
    {
        mesh.mob_carried(mob, &held);
    }
}
