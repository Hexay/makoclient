//! Pixels and light textures against the views recorded by the real client.

use std::fs::{self, File};
use std::path::Path;
use std::sync::OnceLock;

use mako_assets::{BlockAtlas, MinecraftDir};
use mako_render::mesher::{Mesher, TerrainSettings};
use mako_render::{biome_colors, block_models};
use mako_world::SectionPos;
use rayon::prelude::*;

use crate::pixels::{self, Light, Pixels, View};
use crate::render::Studio;
use crate::{Result, VERSION, recording, traces};

/// Channel difference that rounding alone can explain.
const ROUNDING: u8 = 2;
/// Share of pixels that may differ: OpenGL and wgpu round the edges of triangles and texels differently.
const EDGE_SHARE: f64 = 0.02;
/// Share of pixels that may differ together with all their neighbours, which edges hardly ever do.
const PATCH_SHARE: f64 = 0.0005;

fn pixels() -> &'static Pixels {
    static PIXELS: OnceLock<Pixels> = OnceLock::new();
    PIXELS.get_or_init(|| {
        let path = traces().join("block-mesh-189.bin.gz.pixels.gz");
        pixels::read(&path)
            .unwrap_or_else(|e| panic!("{}: {e} (run tools/block-mesh-189.sh)", path.display()))
    })
}

fn difference(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0)
}

/// Our atlas with the animation frames the real client showed at that moment.
fn atlas_as_recorded(mut ours: BlockAtlas) -> BlockAtlas {
    let real = &recording().atlas;
    let base = &real.levels[0];
    for sprite in real.sprites.iter().filter(|s| s.animated) {
        let Some(rect) = ours.tiles.get(&sprite.name) else {
            continue;
        };
        let width = ours.image.width as usize;
        let x = (rect.u0 * width as f32).round() as usize;
        let y = (rect.v0 * ours.image.height as f32).round() as usize;
        for row in 0..sprite.height {
            let from = ((sprite.y + row) * base.width + sprite.x) * 4;
            let to = ((y + row) * width + x) * 4;
            let len = sprite.width * 4;
            ours.image.rgba[to..to + len].copy_from_slice(&base.rgba[from..from + len]);
        }
    }
    ours
}

fn studio() -> Result<Studio> {
    let mut jar = MinecraftDir::locate()?.version(VERSION)?;
    block_models::install_from_jar(&mut jar);
    biome_colors::install_from_jar(&mut jar);
    let atlas = atlas_as_recorded(jar.block_atlas()?);
    let world = &recording().world;
    let sections: Vec<SectionPos> = world
        .columns()
        .flat_map(|(pos, _)| {
            (0..16).map(move |y| SectionPos {
                x: pos.x,
                y,
                z: pos.z,
            })
        })
        .collect();
    let meshes: Vec<_> = sections
        .into_par_iter()
        .map_init(Mesher::new, |mesher, pos| {
            mesher.set_settings(TerrainSettings {
                smooth_lighting: 2,
                fancy: true,
                alternate_blocks: true,
                ..TerrainSettings::default()
            });
            (pos, mesher.mesh_section(world, pos))
        })
        .collect();
    Studio::new(&atlas, &meshes)
}

fn share(wrong: &[bool]) -> f64 {
    wrong.iter().filter(|w| **w).count() as f64 / wrong.len() as f64
}

fn patch_share(wrong: &[bool], view: &View) -> f64 {
    let (width, height) = (view.width as usize, view.height as usize);
    let inside = |i: &usize| {
        let (x, y) = (i % width, i / width);
        x > 0 && y > 0 && x + 1 < width && y + 1 < height
    };
    let whole =
        |i: &usize| (0..3).all(|row| wrong[i + row * width - width - 1..][..3] == [true; 3]);
    let count = (0..wrong.len()).filter(inside).filter(whole).count();
    count as f64 / wrong.len() as f64
}

fn save(path: &Path, view: &View, pixels: impl Iterator<Item = [u8; 3]>) -> Result {
    let mut encoder = png::Encoder::new(File::create(path)?, view.width, view.height);
    encoder.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = pixels.flatten().collect();
    encoder.write_header()?.write_image_data(&bytes)?;
    Ok(())
}

fn save_all(folder: &Path, index: usize, view: &View, ours: &[[u8; 3]]) -> Result {
    let file = |kind| folder.join(format!("{index:02}-{}-{kind}.png", view.name));
    save(&file("ours"), view, ours.iter().copied())?;
    save(&file("real"), view, view.pixels.iter().copied())?;
    let marks = ours.iter().zip(&view.pixels);
    save(
        &file("diff"),
        view,
        marks.map(|(a, b)| [difference(*a, *b).saturating_mul(8); 3]),
    )
}

#[test]
#[ignore = "requires the 1.8.9 jar, a recording of the real client and a graphics card"]
fn pixels_match_the_real_client() -> Result {
    let views = &pixels().views;
    let only = std::env::var("MAKO_MESH_SCENE").ok();
    let folder = traces().join("block-pixels-189");
    fs::create_dir_all(&folder)?;
    let mut studio = studio()?;
    let mut wrong = 0;
    for (index, view) in views.iter().enumerate() {
        if only
            .as_ref()
            .is_some_and(|scene| !view.name.contains(scene))
        {
            continue;
        }
        let ours = studio.draw(view)?;
        let off = |limit: u8| -> Vec<bool> {
            let pairs = ours.iter().zip(&view.pixels);
            pairs.map(|(a, b)| difference(*a, *b) > limit).collect()
        };
        let wrong_pixels = off(ROUNDING);
        let (edges, patches) = (share(&wrong_pixels), patch_share(&wrong_pixels, view));
        println!(
            "{index:02} {:<16} exact {:6.2}%  off by >{ROUNDING}: {:5.2}%  in patches: {:6.3}%",
            view.name,
            100.0 - share(&off(0)) * 100.0,
            edges * 100.0,
            patches * 100.0
        );
        wrong += usize::from(edges > EDGE_SHARE || patches > PATCH_SHARE);
        save_all(&folder, index, view, &ours)?;
    }
    assert!(
        wrong == 0,
        "{wrong} of {} views differ, see {}",
        views.len(),
        folder.display()
    );
    Ok(())
}

fn worst(light: &Light) -> (u8, usize) {
    let cells = light.texture.iter().enumerate();
    cells
        .map(|(i, real)| {
            let ours = light.inputs.light((i / 16) as u8, (i % 16) as u8);
            (difference(ours.map(|c| (c * 255.0) as u8), *real), i)
        })
        .max()
        .unwrap_or_default()
}

#[test]
#[ignore = "requires a recording of the real client"]
fn light_textures_match_the_real_client() {
    let lights = &pixels().lights;
    let wrong: Vec<String> = lights
        .iter()
        .map(|light| (worst(light), light))
        .filter(|((off, _), _)| *off > 1)
        .map(|((off, i), l)| {
            format!(
                "{}: off by {off} at sky {} block {}",
                l.label,
                i / 16,
                i % 16
            )
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} light textures differ:\n{}",
        wrong.len(),
        lights.len(),
        wrong.join("\n")
    );
}
