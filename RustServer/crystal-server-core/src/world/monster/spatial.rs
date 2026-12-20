//! 视野和守卫共用每张地图的只读位置索引。连续查询才建表，第一次写入前立即失效。
//! 这里索引的是实体在列表中的位置，尸体和远处的自有宠物也必须可查，不能用阻挡格代替。
use super::MonsterInstance;
use std::{
    ops::{Deref, DerefMut},
    sync::{
        atomic::{AtomicU8, Ordering},
        OnceLock,
    },
};

const BLOCK: usize = 32;
const MIN_LIST: usize = 128;
const LINEAR_QUERIES: u8 = 3;
const END: usize = usize::MAX;

#[derive(Clone, Debug, Default)]
struct Grid {
    columns: usize,
    rows: usize,
    first: Vec<usize>,
    next: Vec<usize>,
    pets: Vec<usize>,
}

impl Grid {
    fn build(list: &[MonsterInstance], width: u16, height: u16) -> Option<Self> {
        let columns = usize::from(width).div_ceil(BLOCK);
        let rows = usize::from(height).div_ceil(BLOCK);
        // 极稀疏的自定义地图和越界数据保留逐个比对路径。
        if columns == 0 || rows == 0 || columns * rows > list.len().saturating_mul(8) {
            return None;
        }
        let mut grid = Self {
            columns,
            rows,
            first: vec![END; columns * rows],
            next: vec![END; list.len()],
            pets: Vec::new(),
        };
        for (i, m) in list.iter().enumerate().rev() {
            if m.x < 0 || m.y < 0 || m.x >= i32::from(width) || m.y >= i32::from(height) {
                return None;
            }
            let block = (m.y as usize / BLOCK) * columns + (m.x as usize / BLOCK);
            grid.next[i] = std::mem::replace(&mut grid.first[block], i);
            if m.is_pet {
                grid.pets.push(i);
            }
        }
        Some(grid)
    }

    fn visit(&self, x: i32, y: i32, range: u32, mut visit: impl FnMut(usize)) {
        let blocks = |v: i32, limit: usize| {
            let first = v.saturating_sub_unsigned(range).max(0) as usize / BLOCK;
            let last = v.saturating_add_unsigned(range).max(0) as usize / BLOCK;
            first..=last.min(limit - 1)
        };
        for row in blocks(y, self.rows) {
            for column in blocks(x, self.columns) {
                let mut index = self.first[row * self.columns + column];
                while index != END {
                    visit(index);
                    index = self.next[index];
                }
            }
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Monsters {
    entries: Vec<MonsterInstance>,
    width: u16,
    height: u16,
    reads: AtomicU8,
    grid: OnceLock<Option<Grid>>,
}

impl Clone for Monsters {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            ..Self::new(self.width, self.height)
        }
    }
}

impl Monsters {
    pub(crate) fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }

    fn grid(&self) -> Option<&Grid> {
        if self.entries.len() < MIN_LIST {
            return None;
        }
        if let Some(grid) = self.grid.get() {
            return grid.as_ref();
        }
        // 小地图或单人访问无需先扫描整张地图建索引。计数只决定是否优化，不参与状态同步。
        if self.reads.fetch_add(1, Ordering::Relaxed) < LINEAR_QUERIES {
            return None;
        }
        self.grid
            .get_or_init(|| Grid::build(&self.entries, self.width, self.height))
            .as_ref()
    }

    pub(crate) fn nearby(
        &self,
        x: i32,
        y: i32,
        range: u32,
        owner: Option<u32>,
        mut visit: impl FnMut(usize, &MonsterInstance),
    ) {
        let inside = |m: &MonsterInstance| m.x.abs_diff(x) <= range && m.y.abs_diff(y) <= range;
        let owned =
            |m: &MonsterInstance| owner.is_some() && m.is_pet && m.owner_session_id == owner;
        if let Some(grid) = self.grid() {
            grid.visit(x, y, range, |i| {
                let m = &self.entries[i];
                if inside(m) {
                    visit(i, m);
                }
            });
            if owner.is_some() {
                for &i in &grid.pets {
                    let m = &self.entries[i];
                    if owned(m) && !inside(m) {
                        visit(i, m);
                    }
                }
            }
        } else {
            for (i, m) in self.entries.iter().enumerate() {
                if inside(m) || owned(m) {
                    visit(i, m);
                }
            }
        }
    }
}

impl Deref for Monsters {
    type Target = Vec<MonsterInstance>;
    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}
impl DerefMut for Monsters {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // 移动、改变归属、增删、swap_remove、尸体清理都会经过这里。
        self.grid.take();
        *self.reads.get_mut() = 0;
        &mut self.entries
    }
}
impl<'a> IntoIterator for &'a Monsters {
    type Item = &'a MonsterInstance;
    type IntoIter = std::slice::Iter<'a, MonsterInstance>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a> IntoIterator for &'a mut Monsters {
    type Item = &'a mut MonsterInstance;
    type IntoIter = std::slice::IterMut<'a, MonsterInstance>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
