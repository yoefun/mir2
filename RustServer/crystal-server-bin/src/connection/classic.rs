//! Crystal 保留扩展包的编号和编解码，1.76 在分发前关闭扩展玩法。
//! 同时限制 NPC、聊天等共用数据包，避免从其他入口触发同一个功能。
use super::Stage;
use crystal_shared_proto::login::ClientPacketId;

impl super::LoginConnection {
    pub(super) fn owns_skill(&self, spell: u8) -> bool {
        self.characters
            .iter()
            .find(|ch| Some(ch.index) == self.current_char_index)
            .is_some_and(|ch| crystal_game_model::classic::owns_skill(ch.class, spell))
    }
}

impl Stage {
    pub(super) fn accepts(self, packet: ClientPacketId) -> bool {
        use ClientPacketId::*;
        match packet {
            KeepAlive | Disconnect => true,
            ClientVersion => self == Self::Connected,
            NewAccount | Login | ChangePassword => self == Self::VersionChecked,
            NewCharacter | DeleteCharacter | StartGame => self == Self::Select,

            // 保留基础物品、商店、仓库、武器升级、战斗、任务、组队和行会。
            LogOut | Turn | Walk | Run | Chat | MoveItem | StoreItem | TakeBackItem | MergeItem
            | EquipItem | RemoveItem | SplitItem | UseItem | DropItem | DepositRefineItem
            | RetrieveRefineItem | RefineCancel | RefineItem | CheckRefine | DepositTradeItem
            | RetrieveTradeItem | DropGold | PickUp | RequestMapInfo | Inspect | ChangeAMode
            | ChangePMode | ChangeTrade | Attack | Harvest | CallNPC | BuyItem | SellItem
            | RepairItem | BuyItemBack | SRepairItem | MagicKey | Magic | SwitchGroup
            | AddMember | DellMember | GroupInvite | TownRevive | SpellToggle | RequestUserName
            | RequestChatItem | EditGuildMember | EditGuildNotice | GuildInvite
            | GuildNameReturn | RequestGuildInfo | GuildWarReturn | TradeRequest | TradeReply
            | TradeGold | TradeConfirm | TradeCancel | AcceptQuest | FinishQuest | AbandonQuest
            | AddFriend | RemoveFriend | RefreshFriends | AddMemo | NPCConfirmInput | Opendoor => {
                self == Self::InGame
            }

            // 新包必须显式选择版本，绝不隐式开放。
            NewHero
            | TakeBackHeroItem
            | TransferHeroItem
            | SetAutoPotValue
            | SetAutoPotItem
            | SetHeroBehaviour
            | ChangeHero
            | RangeAttack
            | AcceptReincarnation
            | CancelReincarnation
            | UpdateIntelligentCreature
            | IntelligentCreaturePickup
            | RequestIntelligentCreatureUpdates => false,
            ConsignItem | MarketSearch | MarketRefresh | MarketPage | MarketBuy | MarketGetBack
            | MarketSellNow | GameshopBuy | SendMail | ReadMail | CollectParcel | DeleteMail
            | LockMail | MailLockedItem | MailCost | GetRentedItems | ItemRentalRequest
            | ItemRentalFee | ItemRentalPeriod | DepositRentalItem | RetrieveRentalItem
            | CancelItemRental | ItemRentalLockFee | ItemRentalLockItem | ConfirmItemRental => {
                false
            }
            CraftItem
            | FishingCast
            | FishingChangeAutocast
            | AwakeningNeedMaterials
            | AwakeningLockedItem
            | Awakening
            | DisassembleItem
            | DowngradeAwakening
            | ResetAddedItem
            | EquipSlotItem
            | RemoveSlotItem
            | CombineItem => false,
            MarriageRequest
            | MarriageReply
            | ChangeMarriage
            | DivorceRequest
            | DivorceReply
            | ReplaceWedRing
            | AddMentor
            | MentorReply
            | AllowMentor
            | CancelMentor
            | GuildBuffUpdate
            | GuildTerritoryPage
            | PurchaseGuildTerritory
            | GuildStorageGoldChange
            | GuildStorageItemChange
            | ShareQuest
            | GetRanking
            | TeleportToNPC
            | SearchMap
            | Observe
            | ReportIssue => false,
        }
    }
}

pub(super) use crystal_game_model::classic::blocked_command;

#[cfg(test)]
mod tests {
    use super::*;
    use ClientPacketId::*;

    #[test]
    fn stage_transitions_and_extension_packets() {
        for stage in [
            Stage::Connected,
            Stage::VersionChecked,
            Stage::Select,
            Stage::InGame,
        ] {
            assert!(stage.accepts(KeepAlive) && stage.accepts(Disconnect));
            assert_eq!(stage.accepts(ClientVersion), stage == Stage::Connected);
            assert_eq!(stage.accepts(Login), stage == Stage::VersionChecked);
            assert_eq!(stage.accepts(StartGame), stage == Stage::Select);
            for p in [
                Walk,
                Chat,
                Attack,
                Magic,
                UseItem,
                RepairItem,
                TradeConfirm,
                CallNPC,
                SwitchGroup,
                GuildInvite,
                AcceptQuest,
                TownRevive,
                LogOut,
            ] {
                assert_eq!(stage.accepts(p), stage == Stage::InGame);
            }
            for p in [
                NewHero,
                RangeAttack,
                GameshopBuy,
                Awakening,
                CraftItem,
                FishingCast,
                SendMail,
                MarketBuy,
                ItemRentalRequest,
                GuildBuffUpdate,
                MarriageRequest,
                AddMentor,
                GetRanking,
                TeleportToNPC,
                Observe,
                SetAutoPotItem,
            ] {
                assert!(!stage.accepts(p));
            }
        }
    }

    #[test]
    fn shared_inputs_cannot_reenable_hidden_features() {
        for key in [
            "@SummonHero",
            "@MANAGEHERO",
            "@createhero",
            " @riDE ",
            "/addstorage 1",
            "@Market",
        ] {
            assert!(blocked_command(key));
        }
        for key in [
            "@MAIN",
            "@STORAGE",
            "@BUY",
            "@REFINE",
            "聊天",
            "/战士甲 你好",
            "@MYHEROQUEST",
        ] {
            assert!(!blocked_command(key));
        }
    }
}
