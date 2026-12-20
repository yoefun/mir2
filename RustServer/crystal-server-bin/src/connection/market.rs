//! 对话授权和按 C# 顺序出包。背包、价格和持久化提交在 world::commerce 中统一处理。
use crystal_server_core::world::commerce::{Order,Receipt};
use crystal_shared_proto::{
    item::{SSellItem,SRepairItem,SItemRepaired,CBuyItemBack},
    npc::{CBuyItem,CSellItem,CRepairItem,CSRepairItem},
    user::{SGainedGold, SLoseGold},
    login::{CConsignItem, CMarketSearch, CMarketRefresh, CMarketPage, CMarketBuy, CMarketSellNow, CMarketGetBack},
};
use super::{LoginConnection,Stage};

impl LoginConnection {
    fn store_order(&mut self,order:Order,out:&mut Vec<Vec<u8>>)->Option<Receipt>{
        let pages:&[&str]=match order{
            Order::Buy(..)=>&["@BUY","@BUYNEW","@BUYSELL","@BUYSELLNEW"],
            Order::Repurchase(..)=>&["@BUYBACK"],
            Order::Sell(..)=>&["@SELL","@BUYSELL","@BUYSELLNEW"],
            Order::Repair(_,true)=>&["@SREPAIR"],
            Order::Repair(_,false)=>&["@REPAIR"],
        };
        let npc=self.serving(pages)?;
        let book=self.npc_book(npc)?;
        let (account,stats)=(self.account_id.clone()?,self.current_stats.clone()?);
        let result = {
            let mut world = self.world.lock().unwrap();
            if !matches!(order, Order::Sell(..)) && self.quoted_rate != Some(world.merchant_rate(self.session_id, npc)) {
                self.send_system_chat("商铺价格已变动，请重新打开商店。", out);
                return None;
            }
            world.merchant_order(self.session_id, npc, &book, order, account, stats,
                |assets, level, journal, siege| match siege {
                    Some(state) => self.store.save_siege(state, crystal_server_core::world::siege::SiegeWrite::Character(assets, level, journal)),
                    None => self.store.save_progress(assets, level, journal),
                })
        };
        match result{
            Ok(receipt)=>{
                self.current_stats.as_mut()?.gold=i64::from(receipt.balance);
                Some(receipt)
            }
            Err(reason)=>{self.send_system_chat(reason,out);None}
        }
    }

    pub(crate) fn handle_sell_item(&mut self,msg:CSellItem,out:&mut Vec<Vec<u8>>){
        let sale=self.store_order(Order::Sell(msg.unique_id,msg.count),out);
        let reply=SSellItem{unique_id:msg.unique_id,count:msg.count,success:sale.is_some()};
        if let Ok(raw)=reply.encode(){out.push(Self::encode_raw(raw))}
        if let Some(r)=sale {
            if let Ok(raw)=(SGainedGold{gold:r.amount}).encode(){out.push(Self::encode_raw(raw))}
            self.refresh_bag(out);
        }
    }

    pub(crate) fn handle_buy_item(&mut self,msg:CBuyItem,out:&mut Vec<Vec<u8>>){
        if msg.panel_type!=0{return}
        if self.open_npc.as_ref().is_some_and(|(_,key)|key=="@BUYBACK"){
            self.handle_buy_item_back(CBuyItemBack{unique_id:msg.item_index,count:msg.count},out);
            return;
        }
        if let Some(r)=self.store_order(Order::Buy(msg.item_index,msg.count),out){
            if let Ok(raw)=(SLoseGold{gold:r.amount}).encode(){out.push(Self::encode_raw(raw))}
            self.refresh_bag(out);
        }
    }

    pub(crate) fn handle_buy_item_back(&mut self,msg:CBuyItemBack,out:&mut Vec<Vec<u8>>){
        if let Some(r)=self.store_order(Order::Repurchase(msg.unique_id,msg.count),out){
            if let Ok(raw)=(SLoseGold{gold:r.amount}).encode(){out.push(Self::encode_raw(raw))}
            self.refresh_bag(out);
            if let Some(npc)=self.serving(&["@BUYBACK"]).cloned(){
                if let Some(book)=self.npc_book(&npc){
                    if let Err(err)=self.npc_service(&npc,"@BUYBACK",&book,out){
                        self.clear_npc();
                        tracing::warn!(?err,"无法更新回购列表");
                    }
                }
            }
        }
    }

    fn repair(&mut self,unique_id:u64,special:bool,out:&mut Vec<Vec<u8>>){
        if let Ok(raw)=(SRepairItem{unique_id}).encode(){out.push(Self::encode_raw(raw))}
        let Some(r)=self.store_order(Order::Repair(unique_id,special),out) else{return};
        let Some((max_dura,current_dura))=r.repaired else{return};
        if let Ok(raw)=(SLoseGold{gold:r.amount}).encode(){out.push(Self::encode_raw(raw))}
        if let Ok(raw)=(SItemRepaired{unique_id,max_dura,current_dura}).encode(){out.push(Self::encode_raw(raw))}
    }

    pub(crate) fn handle_repair_item(&mut self,msg:CRepairItem,out:&mut Vec<Vec<u8>>){
        self.repair(msg.unique_id,false,out);
    }
    pub(crate) fn handle_srepair_item(&mut self,msg:CSRepairItem,out:&mut Vec<Vec<u8>>){
        self.repair(msg.unique_id,true,out);
    }

    // 扩展玩法的处理器仅为协议兼容保留，经典版在 Stage::accepts 处拒绝。
    pub(crate) fn find_free_inventory_slot_for_new_item(
        &self,
        inv: &crystal_server_core::item::Inventory,
    ) -> Option<usize> {
        let belt_size: usize = 6;
        let inv_len = inv.slots.len();

        let mut free_slot: Option<usize> = None;

        // 1) Prefer non-belt bag area [belt_size .. len)
        if inv_len > belt_size {
            for i in belt_size..inv_len {
                if inv.slots[i].is_none() {
                    free_slot = Some(i);
                    break;
                }
            }
        }

        // 2) If bag is full, fall back to belt area [0 .. belt_size)
        if free_slot.is_none() {
            let upper = belt_size.min(inv_len);
            for i in 0..upper {
                if inv.slots[i].is_none() {
                    free_slot = Some(i);
                    break;
                }
            }
        }

        free_slot
    }

    pub(crate) fn generate_unique_item_id_for_session(&self) -> u64 {
        crystal_server_core::item::next_item_id()
    }

    pub(crate) fn handle_consign_item(&mut self, msg: CConsignItem, _out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // TODO: Implement consign item logic
        // This should:
        // 1. Find item in inventory by unique_id
        // 2. Validate item can be consigned
        // 3. Check consignment fee
        // 4. Create auction listing
        // 5. Remove item from inventory
        // 6. Send appropriate response packets
        
        tracing::debug!(
            "ConsignItem: unique_id={}, price={}, market_type={}",
            msg.unique_id,
            msg.price,
            msg.market_type
        );
    }

    pub(crate) fn handle_market_search(&mut self, msg: CMarketSearch, _out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // TODO: Implement market search logic
        // This should:
        // 1. Set player search filters (match_str, item_type, usermode, min_shape, max_shape, market_type)
        // 2. Search auction listings
        // 3. Send search results to client
        
        tracing::debug!(
            "MarketSearch: match={}, item_type={}, usermode={}, min_shape={}, max_shape={}, market_type={}",
            msg.match_str,
            msg.item_type,
            msg.usermode,
            msg.min_shape,
            msg.max_shape,
            msg.market_type
        );
    }

    pub(crate) fn handle_market_refresh(&mut self, _out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // TODO: Implement market refresh logic
        // This should:
        // 1. Refresh current search with same filters
        // 2. Send updated search results to client
        
        tracing::debug!("MarketRefresh");
    }

    pub(crate) fn handle_market_page(&mut self, msg: CMarketPage, _out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // TODO: Implement market page logic
        // This should:
        // 1. Get market page data for specified page
        // 2. Send market page to client
        
        tracing::debug!("MarketPage: page={}", msg.page);
    }

    pub(crate) fn handle_market_buy(&mut self, msg: CMarketBuy, _out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // TODO: Implement market buy logic
        // This should:
        // 1. Find auction by auction_id
        // 2. Validate bid_price
        // 3. Check if player has enough gold
        // 4. Process purchase or bid
        // 5. Deduct gold
        // 6. Add item to inventory or update bid
        // 7. Send appropriate response packets
        
        tracing::debug!(
            "MarketBuy: auction_id={}, bid_price={}",
            msg.auction_id,
            msg.bid_price
        );
    }

    pub(crate) fn handle_market_sell_now(&mut self, msg: CMarketSellNow, _out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // TODO: Implement market sell now logic
        // This should:
        // 1. Find auction by auction_id
        // 2. Check if player is the seller
        // 3. Accept current highest bid
        // 4. Complete sale
        // 5. Send gold to seller
        // 6. Send item to buyer
        // 7. Remove auction listing
        
        tracing::debug!("MarketSellNow: auction_id={}", msg.auction_id);
    }

    pub(crate) fn handle_market_get_back(&mut self, msg: CMarketGetBack, _out: &mut Vec<Vec<u8>>) {
        if self.stage != Stage::InGame {
            return;
        }

        // TODO: Implement market get back logic
        // This should:
        // 1. Find auction by auction_id
        // 2. Check if player is the seller
        // 3. Based on mode:
        //    - Return item to inventory
        //    - Return gold from bids
        //    - Cancel auction
        // 4. Remove auction listing
        // 5. Send appropriate response packets
        
        tracing::debug!("MarketGetBack: mode={}, auction_id={}", msg.mode, msg.auction_id);
    }
}

