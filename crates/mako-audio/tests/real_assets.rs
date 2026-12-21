#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use mako_assets::MinecraftDir;
use mako_audio::{Catalog, OggStream, decode};

#[test]
#[ignore]
fn every_sound_of_the_players_install_decodes() {
    let store = MinecraftDir::locate().unwrap().asset_store("1.8").unwrap();
    let catalog = Catalog::parse(&store.read("minecraft/sounds.json").unwrap()).unwrap();
    let mut files = BTreeSet::new();
    let mut streamed = 0;
    for name in [
        "dig.grass",
        "step.stone",
        "random.click",
        "game.player.hurt",
    ] {
        assert!(catalog.event(name).is_some(), "missing event {name}");
    }
    for looped in ["mob.guardian.attack", "minecart.base", "minecart.inside"] {
        let picked = catalog.pick(looped, 0.0).unwrap();
        assert!(!picked.stream, "{looped} cannot repeat as a stream");
        files.insert(picked.file);
    }
    for roll in 0..32 {
        for event in ["dig.grass", "step.stone", "random.eat", "music.game"] {
            let picked = catalog.pick(event, roll as f32 / 32.0).unwrap();
            if picked.stream {
                streamed += 1;
            }
            if !picked.stream {
                files.insert(picked.file);
            } else {
                let bytes = store
                    .read(&format!("minecraft/sounds/{}.ogg", picked.file))
                    .unwrap();
                let mut stream = OggStream::open(bytes).unwrap();
                assert!(stream.next_packet().unwrap().is_some());
            }
        }
    }
    let started = std::time::Instant::now();
    let mut values = 0;
    for file in &files {
        let bytes = store.read(&format!("minecraft/sounds/{file}.ogg")).unwrap();
        let sample = decode(&bytes).unwrap();
        values += sample.data.len();
    }
    println!(
        "events={} files={} streamed_picks={} decoded_values={} in {:?}",
        catalog.len(),
        files.len(),
        streamed,
        values,
        started.elapsed()
    );
}
