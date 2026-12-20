use std::{io, path::Path};

use super::data::{CellAttribute, Map, MapCell, MapInfo};

use crate::world::content;

pub use crystal_game_model::terrain::MapFormat;
use crystal_game_model::terrain::Terrain;

pub fn load_map_from_file(info: MapInfo, map_dir: &Path) -> io::Result<Map> {
    let path = map_dir.join(format!("{}.map", info.terrain_file()));
    let bytes = content::read_bytes(&path)?;
    load_map_from_bytes(info, &bytes)
}

pub fn load_map_from_bytes(info: MapInfo, bytes: &[u8]) -> io::Result<Map> {
    let terrain = Terrain::parse(bytes)?;
    let (width, height) = (terrain.width(), terrain.height());
    let cells = terrain
        .attributes()
        .map(|attribute| MapCell { attribute })
        .collect::<Vec<_>>();
    let walkable_cells = compute_walkable_cells(width, height, &cells);

    Ok(Map {
        info,
        width,
        height,
        cells,
        walkable_cells,
    })
}

fn compute_walkable_cells(width: u16, height: u16, cells: &[MapCell]) -> Vec<(u16, u16)> {
    let mut result = Vec::new();
    let h = height as usize;
    for y in 0..height {
        for x in 0..width {
            let idx = x as usize * h + y as usize;
            if let CellAttribute::Walk = cells[idx].attribute {
                result.push((x, y));
            }
        }
    }
    result
}
