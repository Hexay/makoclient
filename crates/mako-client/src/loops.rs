//! Sounds that follow entities for as long as these do something.

use mako_audio::{Audio, Looped, Tone};
use mako_world::entities::{Entity, EntityKind};
use mako_world::{Entities, World};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::animation::Animator;
use crate::entity_particles::{GUARDIAN, GUARDIAN_TARGET, MINECART, guardian_warmup};

const BEAM: &str = "mob.guardian.attack";
const ROLLING: &str = "minecart.base";
const RIDING: &str = "minecart.inside";
const ROLLS: f64 = 0.01;
/// Rolling fades out after 16 blocks. The camera can be 4 blocks from the player.
const ROLLING_HEARD: f64 = 24.0;

type Key = (&'static str, i32);

struct Wanted {
    key: Key,
    tone: Tone,
    /// Whether distance makes it quieter.
    fades: bool,
}

#[derive(Default)]
pub struct Loops {
    playing: FxHashMap<Key, Looped>,
    /// Guardians that began to attack.
    aiming: FxHashSet<i32>,
}

fn is_cart(entity: &Entity) -> bool {
    matches!(entity.kind, EntityKind::Object { kind, .. } if kind == MINECART)
}

fn speed(cart: &Entity) -> Option<f32> {
    let [x, _, z] = cart.smooth.motion;
    let speed = (x * x + z * z).sqrt() as f32;
    (f64::from(speed) >= ROLLS).then_some(speed)
}

fn rolling(id: i32, cart: &Entity, ear: [f64; 3]) -> Option<Wanted> {
    let at = cart.smooth.pos;
    let away: f64 = (0..3).map(|i| (at[i] - ear[i]).powi(2)).sum();
    if away > ROLLING_HEARD * ROLLING_HEARD {
        return None;
    }
    Some(Wanted {
        key: (ROLLING, id),
        tone: Tone {
            at: Some(at),
            volume: speed(cart)?.min(0.5) * 0.7,
            pitch: 1.0,
        },
        fades: true,
    })
}

fn riding(id: i32, cart: &Entity) -> Option<Wanted> {
    Some(Wanted {
        key: (RIDING, id),
        tone: Tone {
            at: None,
            volume: speed(cart)?.min(1.0) * 0.75,
            pitch: 1.0,
        },
        fades: false,
    })
}

fn beam(id: i32, guardian: &Entity, aimed: f32) -> Wanted {
    let share = aimed / f32::from(guardian_warmup(guardian));
    Wanted {
        key: (BEAM, id),
        tone: Tone {
            at: Some(guardian.smooth.pos),
            volume: share * share,
            pitch: 0.7 + 0.5 * share,
        },
        fades: false,
    }
}

impl Loops {
    pub fn clear(&mut self) {
        self.playing.clear();
        self.aiming.clear();
    }

    pub fn attack(&mut self, guardian: i32) {
        self.aiming.insert(guardian);
    }

    pub fn hold(&self, held: bool) {
        for looped in self.playing.values() {
            looped.hold(held);
        }
    }

    fn wanted(
        &mut self,
        entities: &Entities,
        aimed: impl Fn(i32) -> f32,
        vehicle: Option<i32>,
        ear: [f64; 3],
    ) -> Vec<Wanted> {
        self.aiming.retain(|id| {
            entities.get(*id).is_some_and(|entity| {
                entity.kind == EntityKind::Mob { kind: GUARDIAN }
                    && entity.meta_int(GUARDIAN_TARGET) != 0
            })
        });
        let beams = self
            .aiming
            .iter()
            .filter_map(|id| Some(beam(*id, entities.get(*id)?, aimed(*id))));
        let carts = entities.iter().filter(|(_, entity)| is_cart(entity));
        let carts = carts.filter_map(|(id, cart)| rolling(*id, cart, ear));
        let own = vehicle.and_then(|id| {
            let cart = entities.get(id).filter(|entity| is_cart(entity))?;
            riding(id, cart)
        });
        beams.chain(carts).chain(own).collect()
    }

    /// `vehicle`: what the own player rides.
    pub fn tick(
        &mut self,
        audio: &Audio,
        world: &World,
        animator: &Animator,
        vehicle: Option<i32>,
        ear: [f64; 3],
    ) {
        let aimed = |id| {
            animator
                .get(id)
                .map_or(0.0, |motion| motion.creature.beam_ticks())
        };
        let wanted = self.wanted(&world.entities, aimed, vehicle, ear);
        self.playing.retain(|key, looped| {
            !looped.ended() && wanted.iter().any(|wanted| wanted.key == *key)
        });
        for Wanted { key, tone, fades } in wanted {
            self.playing
                .entry(key)
                .or_insert_with(|| audio.play_looped(key.0, tone, fades))
                .set(tone);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use mako_world::FixedPos;

    fn world_with(kind: EntityKind, velocity: [i16; 3]) -> Entities {
        let mut entities = Entities::default();
        let at = FixedPos {
            x: 32 * 8,
            y: 0,
            z: 0,
        };
        entities.spawn(7, Entity::new(kind, at, 0, 0));
        entities.set_velocity(7, velocity);
        entities
    }

    fn cart(velocity: [i16; 3]) -> Entities {
        let kind = MINECART;
        world_with(EntityKind::Object { kind, data: 0 }, velocity)
    }

    fn tones(entities: &Entities, vehicle: Option<i32>, ear: [f64; 3]) -> Vec<(Key, f32)> {
        let wanted = Loops::default().wanted(entities, |_| 0.0, vehicle, ear);
        wanted.iter().map(|w| (w.key, w.tone.volume)).collect()
    }

    #[test]
    fn carts_are_heard_by_their_speed() {
        assert_eq!(
            tones(&cart([1600, 0, 0]), None, [0.0; 3]),
            [((ROLLING, 7), 0.2 * 0.7)]
        );
        // Falling makes no sound, and nothing gets louder than at half a block per tick.
        assert_eq!(tones(&cart([0, -8000, 0]), None, [0.0; 3]), []);
        assert_eq!(
            tones(&cart([0, 0, 8000]), Some(7), [0.0; 3]),
            [((ROLLING, 7), 0.35), ((RIDING, 7), 0.75)]
        );
    }

    #[test]
    fn far_and_resting_carts_take_no_voice() {
        assert_eq!(tones(&cart([1600, 0, 0]), None, [50.0, 0.0, 0.0]), []);
        assert_eq!(tones(&cart([40, 0, 0]), Some(7), [0.0; 3]), []);
    }

    #[test]
    fn a_beam_sounds_from_the_attack_until_the_guardian_looks_away() {
        let mut entities = world_with(EntityKind::Mob { kind: GUARDIAN }, [0; 3]);
        let mut loops = Loops::default();
        let target = |entities: &mut Entities, id: i32| {
            let value = mako_world::MetaValue::Int(id);
            entities.apply_meta(7, GUARDIAN_TARGET as u8, value);
        };
        target(&mut entities, 3);
        assert!(loops.wanted(&entities, |_| 40.0, None, [0.0; 3]).is_empty());
        loops.attack(7);
        let wanted = loops.wanted(&entities, |_| 40.0, None, [0.0; 3]);
        assert_eq!((wanted[0].tone.volume, wanted[0].tone.pitch), (0.25, 0.95));
        assert!(!wanted[0].fades);
        target(&mut entities, 0);
        assert!(loops.wanted(&entities, |_| 40.0, None, [0.0; 3]).is_empty());
        target(&mut entities, 3);
        assert!(loops.wanted(&entities, |_| 40.0, None, [0.0; 3]).is_empty());
    }
}
