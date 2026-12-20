//! 1.76 NPC 的对话页和服务面板。与 NPCScript.Response 相同，先下发对话。
use super::LoginConnection;
use crystal_server_core::world::{
    npc::NpcInfo,
    npc_script::{expand_script, script_path, Book},
    WorldProvider,
};
use crystal_shared_proto::{
    io::{write_bool, write_i32_le},
    item::SUserStorage,
    item_types::UserItemData,
    npc::{SNpcCheckRefine, SNpcGoods, SNpcRefine, SNpcRepair, SNpcSell, SNpcStorage, SNpcsRepair},
};
use std::{
    io,
    path::{Path, PathBuf},
};

impl LoginConnection {
    pub(super) fn envir(&self, part: &str) -> PathBuf {
        let routes = &self.setup.config.routes_path;
        let maps = &self.setup.config.map_path;
        [
            routes.parent().unwrap_or(Path::new(".")).join(part),
            maps.parent()
                .unwrap_or(Path::new("."))
                .join("Envir")
                .join(part),
            Path::new("deploy/Envir").join(part),
            Path::new("Envir").join(part),
        ]
        .into_iter()
        .find(|p| p.is_dir())
        .unwrap_or_else(|| Path::new("Envir").join(part))
    }

    pub(super) fn npc_book(&self, npc: &NpcInfo) -> Option<std::sync::Arc<Book>> {
        if let Some(book) = self
            .world_db
            .npc_books
            .get(&npc.index)
            .filter(|b| b.file == npc.file_name)
        {
            return Some(book.clone());
        }
        // 部分测试或单独注入的 NPC 未走整库导入，仍按相同的目录和编码规则加载。
        let root = self.envir("NPCs");
        let path = script_path(&root, &npc.file_name).ok()?;
        let lines = expand_script(&path, root.parent()?).ok()?;
        Some(std::sync::Arc::new(Book::parse(&npc.file_name, &lines)))
    }

    pub(super) fn in_npc_range(&self, npc: &NpcInfo) -> bool {
        self.world
            .lock()
            .unwrap()
            .can_see_npc(self.session_id, npc, Self::DATA_RANGE as u32)
    }

    pub(super) fn clear_npc(&mut self) {
        self.current_storage_npc_id = None;
        self.open_npc = None;
        self.quoted_rate = None;
        self.npc_links.clear();
    }

    pub(super) fn serving(&self, keys: &[&str]) -> Option<&NpcInfo> {
        let (index, key) = self.open_npc.as_ref()?;
        let npc = self.world_db.get_npc_info(*index)?;
        (keys.contains(&key.as_str()) && self.in_npc_range(npc) && self.known_npcs.contains(index))
            .then_some(npc)
    }

    pub(super) fn send_storage(
        slots: &[Option<UserItemData>],
        out: &mut Vec<Vec<u8>>,
    ) -> io::Result<()> {
        let slots = &slots[..slots.len().min(80)];
        let mut storage_bytes = Vec::new();
        write_bool(&mut storage_bytes, !slots.is_empty())?;
        if !slots.is_empty() {
            write_i32_le(&mut storage_bytes, slots.len() as i32)?;
            for item in slots {
                write_bool(&mut storage_bytes, item.is_some())?;
                if let Some(item) = item {
                    item.encode(&mut storage_bytes)?;
                }
            }
        }
        let raw = SUserStorage { storage_bytes }.encode()?;
        if raw.payload.len() > 65531 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "仓库数据过大"));
        }
        out.push(Self::encode_raw(raw));
        Ok(())
    }

    pub(super) fn npc_service(
        &mut self,
        npc: &NpcInfo,
        key: &str,
        book: &Book,
        out: &mut Vec<Vec<u8>>,
    ) -> io::Result<()> {
        self.open_npc = Some((npc.index, key.to_string()));
        let rate = self.world.lock().unwrap().merchant_rate(self.session_id,npc);
        self.quoted_rate = Some(rate);
        match key {
            "@BUY" | "@BUYNEW" | "@BUYSELL" | "@BUYSELLNEW" | "@BUYBACK" => {
                let goods = if key == "@BUYBACK" {
                    self.world.lock().unwrap().buyback_items_for(
                        self.session_id,
                        self.current_map_index,
                        npc.index,
                    )
                } else {
                    book.goods
                        .iter()
                        .enumerate()
                        .filter_map(|(i, (name, count))| {
                            // 过滤扩展物品后也保留原 [TRADE] 行号，购买时按同一个行号校验。
                            let info = self
                                .world_db
                                .item_infos
                                .iter()
                                .find(|info| info.name.eq_ignore_ascii_case(name))?;
                            Some(Self::make_shop_user_item(
                                info,
                                ((npc.index as u64) << 32) + i as u64 + 1,
                                *count,
                            ))
                        })
                        .collect()
                };
                let goods_bytes = Self::build_npc_goods_bytes(&goods, rate, 0, false)?;
                let raw = SNpcGoods { goods_bytes }.encode();
                if raw.payload.len() > 65531 {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "商品列表过长"));
                }
                out.push(Self::encode_raw(raw));
                if key.starts_with("@BUYSELL") {
                    out.push(Self::encode_raw(SNpcSell.encode()));
                }
            }
            "@SELL" => out.push(Self::encode_raw(SNpcSell.encode())),
            "@REPAIR" => out.push(Self::encode_raw(SNpcRepair { rate }.encode()?)),
            "@SREPAIR" => out.push(Self::encode_raw(SNpcsRepair { rate }.encode()?)),
            "@STORAGE" => {
                let Some(account) = self.account_id.as_deref() else {
                    return Ok(());
                };
                let storage = self
                    .store
                    .load_account_storage(account)
                    .map_err(|err| io::Error::other(format!("{err:?}")))?;
                if let Some(storage) = storage {
                    Self::send_storage(&storage.slots, out)?;
                } else {
                    Self::send_storage(&vec![None; 80], out)?;
                }
                self.current_storage_npc_id = Some(npc.index as u32);
                out.push(Self::encode_raw(SNpcStorage.encode()));
            }
            "@CREATEGUILD" | "@REQUESTWAR" => self.guild_prompt(key, out),
            "@REFINECOLLECT" => self.collect_refine(out),
            "@REFINE" => {
                self.handle_refine_cancel(out);
                let world = self.world.lock().unwrap();
                if world.has_refine_materials(self.session_id) {
                    self.open_npc = None;
                    return Ok(());
                }
                // NPCScript.RefineKey 返回配置的升级单价，与商店费率无关。
                let rate = (world.refine_cost_multiplier() / 10) as f32;
                let refining = world.player_refinement(self.session_id).is_some();
                drop(world);
                if refining {
                    self.send_system_chat("已有一把武器正在升级。", out);
                }
                out.push(Self::encode_raw(SNpcRefine { rate, refining }.encode()?));
            }
            "@REFINECHECK" => out.push(Self::encode_raw(SNpcCheckRefine.encode())),
            _ => {}
        }
        Ok(())
    }
}
