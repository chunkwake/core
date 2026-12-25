package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import org.bukkit.Instrument;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.Note;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.BlockState;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Hanging;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Projectile;
import org.bukkit.entity.Vehicle;
import org.bukkit.event.block.*;
import org.bukkit.event.inventory.*;
import org.bukkit.event.vehicle.*;
import org.bukkit.event.world.*;
import org.bukkit.inventory.CraftingRecipe;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.ShapelessRecipe;

/** События таблицы {@link EventTable}: блоки, мир, транспорт (240–309, {@code live::Event}). */
final class WorldEventTable {
    private WorldEventTable() {}

    static void register() {
        blocks();
        machines();
        vehicles();
        world();
    }

    /** Будущее состояние блока ({@code event.getNewState()}): плагин может подменить данные. */
    static final class NewState {
        private final Block block;
        private BlockData data;

        NewState(Block block, String data) {
            this.block = block;
            this.data = BlockDataImpl.parse(data);
        }

        BlockState api() { return Stub.of(BlockState.class, this); }

        public Block getBlock() { return block; }
        public BlockData getBlockData() { return data.clone(); }
        public void setBlockData(BlockData d) { data = d.clone(); }
        public org.bukkit.Material getType() { return data.getMaterial(); }
        public void setType(org.bukkit.Material m) { data = BlockDataImpl.parse(m.getKey().toString()); }
        public org.bukkit.World getWorld() { return block.getWorld(); }
        public int getX() { return block.getX(); }
        public int getY() { return block.getY(); }
        public int getZ() { return block.getZ(); }
        public Location getLocation() { return block.getLocation(); }

        String string() { return data.getAsString(); }
    }

    /** Строки {@code x y z состояние} начиная с {@code from}. */
    private static List<BlockState> states(EventTable.Ctx c, int from) {
        List<BlockState> out = new ArrayList<>();
        for (int i = from; i < c.lines(); i++) {
            String[] f = c.line(i).split(" ");
            if (f.length == 4) {
                out.add(new NewState(c.world().getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]),
                        Integer.parseInt(f[2])), f[3]).api());
            }
        }
        return out;
    }

    /** Событие с новым состоянием: отмена — {@code c}, подмена — {@code s <состояние>}. */
    private static String state(EventTable.Ctx c, org.bukkit.event.Event e, NewState s) {
        if (c.call(e)) {
            return "c";
        }
        String now = s.string();
        return now.equals(BlockDataImpl.parse(c.line(1)).getAsString()) ? "" : "s " + now;
    }

    private static List<ItemStack> stacks(EventTable.Ctx c, int from) {
        List<ItemStack> out = new ArrayList<>();
        for (int i = from; i < c.lines(); i++) {
            ItemStack s = c.stack(i);
            if (s != null) {
                out.add(s);
            }
        }
        return out;
    }

    private static String lines(List<ItemStack> stacks) {
        StringBuilder out = new StringBuilder("i");
        for (ItemStack s : stacks) {
            out.append('\n').append(EventTable.line(s));
        }
        return out.toString();
    }

    private static <T> T as(Class<T> type, Entity e) {
        return type.isInstance(e) ? type.cast(e) : null;
    }

    private static void blocks() {
        // 240: строка источника `x y z`, ниже соседи `x y z состояние`; ответ — `1`/`0` на каждого.
        EventTable.on(240, c -> {
            Block source = c.block(0);
            StringBuilder out = new StringBuilder();
            for (int i = 1; i < c.lines(); i++) {
                String[] f = c.line(i).split(" ");
                if (f.length != 4) {
                    continue;
                }
                Block at = c.world().getBlockAt(Integer.parseInt(f[0]), Integer.parseInt(f[1]), Integer.parseInt(f[2]));
                out.append(c.call(new BlockPhysicsEvent(at, BlockDataImpl.parse(f[3]), source)) ? '1' : '0');
            }
            return out.toString();
        }, BlockPhysicsEvent.getHandlerList());
        // 241–246: `x y z …` и новое состояние строкой ниже.
        EventTable.on(241, c -> {
            Block b = c.block(0);
            NewState s = new NewState(b, c.line(1));
            return state(c, new BlockFadeEvent(b, s.api()), s);
        }, BlockFadeEvent.getHandlerList());
        EventTable.on(242, c -> {
            Block b = c.block(0);
            NewState s = new NewState(b, c.line(1));
            org.bukkit.entity.Entity by = c.entity(3);
            return state(c, by == null ? new BlockFormEvent(b, s.api())
                    : new org.bukkit.event.block.EntityBlockFormEvent(by, b, s.api()), s);
        }, BlockFormEvent.getHandlerList());
        EventTable.on(243, c -> {
            Block b = c.block(0);
            NewState s = new NewState(b, c.line(1));
            return state(c, new BlockSpreadEvent(b, c.block(3), s.api()), s);
        }, BlockSpreadEvent.getHandlerList());
        EventTable.on(244, c -> {
            Block b = c.block(0);
            NewState s = new NewState(b, c.line(1));
            return state(c, new BlockGrowEvent(b, s.api()), s);
        }, BlockGrowEvent.getHandlerList());
        EventTable.on(246, c -> {
            Block b = c.block(0);
            NewState s = new NewState(b, c.line(1));
            return state(c, new MoistureChangeEvent(b, s.api()), s);
        }, MoistureChangeEvent.getHandlerList());
        EventTable.on(247, c -> {
            Block b = c.block(0);
            BlockData now = BlockDataImpl.parse(c.line(1));
            FluidLevelChangeEvent e = new FluidLevelChangeEvent(b, now);
            if (c.call(e)) {
                return "c";
            }
            String s = e.getNewData().getAsString();
            return s.equals(now.getAsString()) ? "" : "s " + s;
        }, FluidLevelChangeEvent.getHandlerList());
        // 248: `откуда куда` → `c`, пусто или новое место `x y z` (яйцо дракона).
        EventTable.on(248, c -> {
            Block to = c.block(3);
            BlockFromToEvent e = new BlockFromToEvent(c.block(0), to);
            if (c.call(e)) {
                return "c";
            }
            Block at = e.getToBlock();
            return at.equals(to) ? "" : at.getX() + " " + at.getY() + " " + at.getZ();
        }, BlockFromToEvent.getHandlerList());
        // 307: `x y z` губки и осушённые клетки `x y z состояние` → `c` или пусто.
        EventTable.on(307, c -> c.cancel(new org.bukkit.event.block.SpongeAbsorbEvent(c.block(0), states(c, 1))),
                org.bukkit.event.block.SpongeAbsorbEvent.getHandlerList());
        // 308: `x y z HAND` и урожай → `c`, пусто или `i` и стопки.
        EventTable.on(308, c -> {
            Player p = c.player();
            if (p == null) {
                return "";
            }
            List<ItemStack> drops = stacks(c, 1);
            var e = new org.bukkit.event.player.PlayerHarvestBlockEvent(p, c.block(0),
                    c.of(EquipmentSlot.class, 3), drops);
            return c.call(e) ? "c" : lines(e.getItemsHarvested());
        }, org.bukkit.event.player.PlayerHarvestBlockEvent.getHandlerList());
        // 309: `x y z слои сущность|-` и предмет → `c` или слои.
        EventTable.on(309, c -> {
            Entity by = c.entity(4);
            var e = by == null
                    ? new io.papermc.paper.event.block.CompostItemEvent(c.block(0), c.stackOrAir(1), c.i(3))
                    : new io.papermc.paper.event.entity.EntityCompostItemEvent(by, c.block(0), c.stackOrAir(1), c.i(3));
            return c.call(e) ? "c" : Integer.toString(e.getLevelsToRaise());
        }, io.papermc.paper.event.block.CompostItemEvent.getHandlerList());
        // 310: `x y z ставят(1|0)` и растение → `c` или пусто.
        EventTable.on(310, c -> c.player() == null ? "" : c.cancel(
                new io.papermc.paper.event.player.PlayerFlowerPotManipulateEvent(
                        c.player(), c.block(0), c.stackOrAir(1), c.b(3))),
                io.papermc.paper.event.player.PlayerFlowerPotManipulateEvent.getHandlerList());
        // 311: `x y z HAND`, ножницы, дроп → `c`, пусто или `i` и стопки.
        EventTable.on(311, c -> {
            Player p = c.player();
            if (p == null) {
                return "";
            }
            var e = new io.papermc.paper.event.block.PlayerShearBlockEvent(p, c.block(0), c.stackOrAir(1),
                    c.of(EquipmentSlot.class, 3), stacks(c, 2));
            return c.call(e) ? "c" : lines(e.getDrops());
        }, io.papermc.paper.event.block.PlayerShearBlockEvent.getHandlerList());
        // 249: `x y z ПРИЧИНА сущность` и новое состояние.
        EventTable.on(249, c -> {
            Block b = c.block(0);
            NewState s = new NewState(b, c.line(1));
            return state(c, new CauldronLevelChangeEvent(b, c.entity(4),
                    c.of(CauldronLevelChangeEvent.ChangeReason.class, 3), s.api()), s);
        }, CauldronLevelChangeEvent.getHandlerList());
        // 251: `x y z FACE мгновенно(1|0)` → `c`, `i` (сломать сразу) или пусто.
        EventTable.on(251, c -> {
            Player p = c.player();
            if (p == null) {
                return "";
            }
            BlockDamageEvent e = new BlockDamageEvent(p, c.block(0), c.face(3),
                    p.getInventory().getItemInMainHand(), c.b(4));
            if (c.call(e)) {
                return "c";
            }
            return e.getInstaBreak() && !c.b(4) ? "i" : "";
        }, BlockDamageEvent.getHandlerList());
        EventTable.on(252, c -> {
            Player p = c.player();
            if (p != null) {
                c.call(new BlockDamageAbortEvent(p, c.block(0), p.getInventory().getItemInMainHand()));
            }
            return "";
        }, BlockDamageAbortEvent.getHandlerList());
        // 253: `x y z HAND|OFF_HAND можно(1|0)` и состояние → `1`/`0`.
        EventTable.on(253, c -> {
            BlockCanBuildEvent e = new BlockCanBuildEvent(c.block(0), c.player(),
                    BlockDataImpl.parse(c.line(1)), c.b(4), c.of(EquipmentSlot.class, 3));
            c.call(e);
            return e.isBuildable() ? "1" : "0";
        }, BlockCanBuildEvent.getHandlerList());
        // 254: `x y z HAND|OFF_HAND ax ay az` и поставленные блоки `x y z состояние`.
        EventTable.on(254, c -> {
            Player p = c.player();
            if (p == null) {
                return "";
            }
            EquipmentSlot hand = c.of(EquipmentSlot.class, 3);
            BlockMultiPlaceEvent e = new BlockMultiPlaceEvent(states(c, 1), c.block(4),
                    p.getInventory().getItem(hand), p, true, hand);
            return c.call(e) || !e.canBuild() ? "c" : "";
        }, BlockMultiPlaceEvent.getHandlerList());
        // 255: `x y z состояние` и стопки дропа → `c`, пусто или `i` и оставшиеся.
        EventTable.on(255, c -> {
            Player p = c.player();
            if (p == null) {
                return "";
            }
            Block b = c.block(0);
            List<ItemStack> drops = stacks(c, 1);
            List<Item> items = new ArrayList<>();
            for (ItemStack s : drops) {
                items.add(Stub.of(Item.class, new BlockEvents.GroundItem(b.getLocation().add(0.5, 0.5, 0.5), s)));
            }
            int before = items.size();
            BlockDropItemEvent e = new BlockDropItemEvent(b, new NewState(b, c.f(3)).api(), p, items);
            if (c.call(e)) {
                return "c";
            }
            List<ItemStack> left = new ArrayList<>();
            boolean changed = e.getItems().size() != before;
            for (Item i : e.getItems()) {
                left.add(i.getItemStack());
            }
            for (int i = 0; !changed && i < left.size(); i++) {
                changed = !EventTable.line(left.get(i)).equals(c.line(i + 1));
            }
            return changed ? lines(left) : "";
        }, BlockDropItemEvent.getHandlerList());
        // 256: `x y z` удобренного блока и изменения `x y z состояние` → `c` или пусто.
        EventTable.on(256, c -> c.cancel(new BlockFertilizeEvent(c.block(0), c.player(), states(c, 1))),
                BlockFertilizeEvent.getHandlerList());
        // 257: `x y z ПОРОДА мука(1|0)` и блоки дерева → `c` или пусто.
        EventTable.on(257, c -> c.cancel(new StructureGrowEvent(c.block(0).getLocation(),
                c.of(org.bukkit.TreeType.class, 3), c.b(4), c.player(), states(c, 1))),
                StructureGrowEvent.getHandlerList());
        // 258: `x y z инструмент нота` → `c`, пусто или `инструмент нота`.
        EventTable.on(258, c -> {
            Instrument instrument = Instrument.valueOf(c.f(3));
            Note note = new Note(c.i(4));
            NotePlayEvent e = new NotePlayEvent(c.block(0), instrument, note);
            if (c.call(e)) {
                return "c";
            }
            return e.getInstrument() == instrument && e.getNote().getId() == note.getId()
                    ? "" : e.getInstrument().name() + " " + e.getNote().getId();
        }, NotePlayEvent.getHandlerList());
        // Подкласс Paper: слушатели обоих `BellRingEvent`.
        EventTable.on(259, c -> c.cancel(new io.papermc.paper.event.block.BellRingEvent(
                c.block(0), c.face(3), c.entity(4))),
                BellRingEvent.getHandlerList());
        // 261: `x y z FACE сила снаряд` → `c`, пусто или новая сила.
        EventTable.on(261, c -> {
            Projectile p = as(Projectile.class, c.entity(5));
            if (p == null) {
                return "";
            }
            var e = new io.papermc.paper.event.block.TargetHitEvent(p, c.block(0), c.face(3), c.i(4));
            if (c.call(e)) {
                return "c";
            }
            return e.getSignalStrength() == c.i(4) ? "" : Integer.toString(e.getSignalStrength());
        }, io.papermc.paper.event.block.TargetHitEvent.getHandlerList());
        // 332: `x y z причина сущность x y z` → `c`; последние три бывают `-`.
        EventTable.on(332, c -> c.cancel(new org.bukkit.event.block.TNTPrimeEvent(c.block(0),
                org.bukkit.event.block.TNTPrimeEvent.PrimeCause.valueOf(c.f(3)), c.entity(4),
                c.f(5).equals("-") ? null : c.block(5))),
                org.bukkit.event.block.TNTPrimeEvent.getHandlerList());
        // 333: `мир было стало тики` → `c`, пусто или `стало тики`.
        EventTable.on(333, c -> {
            org.bukkit.World w = c.server.world(c.f(0)).api;
            double size = Double.parseDouble(c.f(2));
            long ticks = Long.parseLong(c.f(3));
            var type = io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.Type.class;
            var e = new io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent(w, w.getWorldBorder(),
                    Enum.valueOf(type, ticks > 0 ? "STARTED_MOVE" : "INSTANT_MOVE"),
                    Double.parseDouble(c.f(1)), size, ticks);
            if (c.call(e)) {
                return "c";
            }
            return e.getNewSize() == size && e.getDurationTicks() == ticks ? ""
                    : e.getNewSize() + " " + e.getDurationTicks();
        }, io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent.getHandlerList());
        EventTable.on(334, c -> {
            org.bukkit.World w = c.server.world(c.f(0)).api;
            c.call(new io.papermc.paper.event.world.border.WorldBorderBoundsChangeFinishEvent(w,
                    w.getWorldBorder(), Double.parseDouble(c.f(1)), Double.parseDouble(c.f(2)),
                    Long.parseLong(c.f(3))));
            return "";
        }, io.papermc.paper.event.world.border.WorldBorderBoundsChangeFinishEvent.getHandlerList());
        // 335: `мир x z x z` → `c`, пусто или `x z`.
        EventTable.on(335, c -> {
            org.bukkit.World w = c.server.world(c.f(0)).api;
            var to = new org.bukkit.Location(w, Double.parseDouble(c.f(3)), 0, Double.parseDouble(c.f(4)));
            var e = new io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent(w, w.getWorldBorder(),
                    new org.bukkit.Location(w, Double.parseDouble(c.f(1)), 0, Double.parseDouble(c.f(2))),
                    to.clone());
            if (c.call(e)) {
                return "c";
            }
            return e.getNewCenter().equals(to) ? "" : e.getNewCenter().getX() + " " + e.getNewCenter().getZ();
        }, io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent.getHandlerList());
        // 336: `имя ADDED|REMOVED uuid` → `c`.
        EventTable.on(336, c -> c.cancel(new io.papermc.paper.event.server.WhitelistStateUpdateEvent(
                org.bukkit.Bukkit.createProfile(c.f(2).equals("-") ? java.util.UUID.nameUUIDFromBytes(
                        ("OfflinePlayer:" + c.f(0)).getBytes(java.nio.charset.StandardCharsets.UTF_8))
                        : java.util.UUID.fromString(c.f(2)), c.f(0)),
                io.papermc.paper.event.server.WhitelistStateUpdateEvent.WhitelistStatus.valueOf(c.f(1)))),
                io.papermc.paper.event.server.WhitelistStateUpdateEvent.getHandlerList());
        // 345: `номер торговца`, сделка → `c` или `использование опыт`.
        PlayerEventTable.on(345, (c, p) -> {
            var merchant = VirtualMerchant.byId(c.i(0));
            if (merchant == null) {
                return "";
            }
            var recipe = Trades.recipe(c, 1);
            var e = new io.papermc.paper.event.player.PlayerPurchaseEvent(p, merchant, recipe,
                    recipe.hasExperienceReward(), true);
            return c.call(e) ? "c" : (e.willIncreaseTradeUses() ? "1 " : "0 ") + (e.isRewardingExp() ? "1" : "0");
        }, io.papermc.paper.event.player.PlayerPurchaseEvent.getHandlerList());
        // 344: `поплавок состояние`.
        EventTable.on(344, c -> {
            if (c.entity(0) instanceof org.bukkit.entity.FishHook hook) {
                c.call(new io.papermc.paper.event.entity.FishHookStateChangeEvent(hook,
                        org.bukkit.entity.FishHook.HookState.valueOf(c.f(1))));
            }
            return "";
        }, io.papermc.paper.event.entity.FishHookStateChangeEvent.getHandlerList());
        // 263: `x y z состояние опыт выпадет(1|0)` — блок сломан сервером без игрока.
        EventTable.on(263, c -> {
            Block b = c.block(0);
            var e = new com.destroystokyo.paper.event.block.BlockDestroyEvent(b,
                    BlockDataImpl.parse("minecraft:air"), BlockDataImpl.parse(c.f(3)), c.i(4), c.b(5));
            if (c.call(e)) {
                return "c";
            }
            return e.willDrop() == c.b(5) ? "" : e.willDrop() ? "1" : "0";
        }, com.destroystokyo.paper.event.block.BlockDestroyEvent.getHandlerList());
        // 264: `x y z sx sy sz` и дроп → пусто или `i` и новый дроп.
        EventTable.on(264, c -> {
            List<ItemStack> drops = stacks(c, 1);
            List<ItemStack> before = List.copyOf(drops);
            var e = new io.papermc.paper.event.block.BlockBreakBlockEvent(c.block(0), c.block(3), drops);
            c.call(e);
            return drops.equals(before) ? "" : lines(drops);
        }, io.papermc.paper.event.block.BlockBreakBlockEvent.getHandlerList());
        // 266: `x y z заряд` → `c`, пусто или новый заряд.
        EventTable.on(266, c -> {
            var e = new SculkBloomEvent(c.block(0), c.i(3));
            if (c.call(e)) {
                return "c";
            }
            return e.getCharge() == c.i(3) ? "" : Integer.toString(e.getCharge());
        }, SculkBloomEvent.getHandlerList());
        // 267: `x y z событие сущность` → `c` или пусто.
        EventTable.on(267, c -> {
            var event = gameEvent(c.f(3));
            return event == null ? "" : c.cancel(new BlockReceiveGameEvent(event, c.block(0), c.entity(4)));
        }, BlockReceiveGameEvent.getHandlerList());
        // 268: `x y z событие радиус сущность` → `c` или пусто.
        EventTable.on(268, c -> {
            var event = gameEvent(c.f(3));
            return event == null ? "" : c.cancel(new GenericGameEvent(event, c.block(0).getLocation(),
                    c.entity(5), c.i(4), false));
        }, GenericGameEvent.getHandlerList());
    }

    private static org.bukkit.GameEvent gameEvent(String key) {
        NamespacedKey k = NamespacedKey.fromString(key.toLowerCase(Locale.ROOT));
        return k == null ? null : org.bukkit.Registry.GAME_EVENT.get(k);
    }

    private static void machines() {
        // 270: `x y z время` и топливо → `c` или `время горит(1|0)`.
        EventTable.on(270, c -> {
            var e = new FurnaceBurnEvent(c.block(0), c.stackOrAir(1), c.i(3));
            if (c.call(e)) {
                return "c";
            }
            return e.getBurnTime() + " " + (e.isBurning() ? "1" : "0");
        }, FurnaceBurnEvent.getHandlerList());
        // 501: `сущность x y z` → `c` или пусто.
        EventTable.on(501, c -> {
            var entity = c.entity(0);
            return entity == null ? ""
                    : c.cancel(new io.papermc.paper.event.entity.EntityInsideBlockEvent(entity, c.block(1)));
        }, io.papermc.paper.event.entity.EntityInsideBlockEvent.getHandlerList());
        // 502: `x y z структура` → пусто, `c`, `f x y z` или `s имена`.
        EventTable.on(502, c -> {
            List<org.bukkit.generator.structure.Structure> asked = structures(c.f(3));
            var e = new io.papermc.paper.event.world.StructuresLocateEvent(c.world(), c.at(0),
                    new java.util.ArrayList<>(asked), 100, false);
            if (c.call(e)) {
                return "c";
            }
            var result = e.getResult();
            if (result != null) {
                Location at = result.position();
                return "f " + at.getBlockX() + " " + at.getBlockY() + " " + at.getBlockZ();
            }
            if (e.getStructures().equals(asked)) {
                return "";
            }
            return "s " + e.getStructures().stream()
                    .map(s -> org.bukkit.Registry.STRUCTURE.getKeyOrThrow(s).toString())
                    .collect(java.util.stream.Collectors.joining(","));
        }, io.papermc.paper.event.world.StructuresLocateEvent.getHandlerList());
        // 503: `x y z имя` источника и приёмника, начала ли отдача → маска запрещённых слотов.
        EventTable.on(503, c -> {
            var from = c.block(0).getState();
            var to = c.block(4).getState();
            if (!(from instanceof org.bukkit.inventory.InventoryHolder source)
                    || !(to instanceof org.bukkit.inventory.InventoryHolder destination)) {
                return "";
            }
            var e = new io.papermc.paper.event.inventory.PrepareHopperTransferEvent(
                    source.getInventory(), destination.getInventory(), c.b(8));
            c.call(e);
            long mask = 0;
            for (int slot = 0; slot < 64; slot++) {
                if (!e.isSlotAllowed(slot)) {
                    mask |= 1L << slot;
                }
            }
            return mask == 0 ? "" : Long.toUnsignedString(mask);
        }, io.papermc.paper.event.inventory.PrepareHopperTransferEvent.getHandlerList());
        // 271: `x y z`, сырьё, результат → `c`, пусто или `r <стопка>`.
        EventTable.on(271, c -> {
            var e = new FurnaceSmeltEvent(c.block(0), c.stackOrAir(1), c.stackOrAir(2));
            if (c.call(e)) {
                return "c";
            }
            String now = EventTable.line(e.getResult());
            return now.equals(c.line(2)) ? "" : "r " + now;
        }, FurnaceSmeltEvent.getHandlerList());
        // 272: `x y z время` и сырьё → новое время готовки.
        EventTable.on(272, c -> {
            var e = new FurnaceStartSmeltEvent(c.block(0), c.stackOrAir(1), null, c.i(3));
            c.call(e);
            return e.getTotalCookTime() == c.i(3) ? "" : Integer.toString(e.getTotalCookTime());
        }, FurnaceStartSmeltEvent.getHandlerList());
        // 273: `x y z топливо`, три бутылки до и три результата → `c`, пусто или `i` и три стопки.
        EventTable.on(273, c -> {
            List<ItemStack> results = new ArrayList<>();
            String[] was = new String[3];
            for (int i = 0; i < 3; i++) {
                ItemStack result = c.stackOrAir(i + 4);
                was[i] = EventTable.line(result);
                results.add(result);
            }
            if (!(c.block(0).getState() instanceof org.bukkit.block.BrewingStand stand)) {
                return "";
            }
            var e = new BrewEvent(c.block(0), stand.getInventory(), results, c.i(3));
            if (c.call(e)) {
                return "c";
            }
            StringBuilder out = new StringBuilder("i");
            boolean changed = false;
            for (int i = 0; i < 3; i++) {
                String now = EventTable.line(i < e.getResults().size() ? e.getResults().get(i) : null);
                changed |= !now.equals(was[i]);
                out.append('\n').append(now);
            }
            return changed ? out.toString() : "";
        }, BrewEvent.getHandlerList());
        // 274: `x y z мощность` и топливо → `c` или `мощность тратить(1|0)`.
        EventTable.on(274, c -> {
            var e = new BrewingStandFuelEvent(c.block(0), c.stackOrAir(1), c.i(3));
            if (c.call(e)) {
                return "c";
            }
            return e.getFuelPower() + " " + (e.isConsuming() ? "1" : "0");
        }, BrewingStandFuelEvent.getHandlerList());
        // 275: `x y z` и результат → `c`, пусто или `r <стопка>`.
        EventTable.on(275, c -> {
            ItemStack result = c.stackOrAir(1);
            CraftingRecipe recipe = new ShapelessRecipe(NamespacedKey.minecraft("crafter"),
                    result.isEmpty() ? ItemStack.of(org.bukkit.Material.STONE) : result);
            var e = new CrafterCraftEvent(c.block(0), recipe, result);
            if (c.call(e)) {
                return "c";
            }
            String now = EventTable.line(e.getResult());
            return now.equals(c.line(1)) ? "" : "r " + now;
        }, CrafterCraftEvent.getHandlerList());
        // 276: `x y z цель` и предмет → `c` (не надевать) или пусто.
        EventTable.on(276, c -> {
            LivingEntity target = as(LivingEntity.class, c.entity(3));
            return target == null ? ""
                    : c.cancel(new BlockDispenseArmorEvent(c.block(0), c.stackOrAir(1), target));
        }, BlockDispenseArmorEvent.getHandlerList());
        // 277: `x y z слот` и предмет → `c` или пусто.
        EventTable.on(277, c -> c.cancel(new io.papermc.paper.event.block.BlockPreDispenseEvent(
                c.block(0), c.stackOrAir(1), c.i(3))),
                io.papermc.paper.event.block.BlockPreDispenseEvent.getHandlerList());
        EventTable.on(278, c -> c.cancel(new io.papermc.paper.event.block.BlockFailedDispenseEvent(c.block(0))),
                io.papermc.paper.event.block.BlockFailedDispenseEvent.getHandlerList());
        EventTable.on(279, c -> {
            c.call(new io.papermc.paper.event.block.BeaconActivatedEvent(c.block(0)));
            return "";
        }, io.papermc.paper.event.block.BeaconActivatedEvent.getHandlerList());
        EventTable.on(280, c -> {
            c.call(new io.papermc.paper.event.block.BeaconDeactivatedEvent(c.block(0)));
            return "";
        }, io.papermc.paper.event.block.BeaconDeactivatedEvent.getHandlerList());
        // 281: `x y z эффект усиление тики основной(1|0)` — на игрока события → `c` или пусто.
        EventTable.on(281, c -> {
            Player p = c.player();
            var type = org.bukkit.potion.PotionEffectType.getByKey(NamespacedKey.fromString(c.f(3)));
            if (p == null || type == null) {
                return "";
            }
            var effect = new org.bukkit.potion.PotionEffect(type, c.i(5), c.i(4), true, true);
            return c.cancel(new com.destroystokyo.paper.event.block.BeaconEffectEvent(
                    c.block(0), effect, p, c.b(6)));
        }, com.destroystokyo.paper.event.block.BeaconEffectEvent.getHandlerList());
    }

    private static Vehicle vehicle(EventTable.Ctx c) {
        return as(Vehicle.class, c.entity(0));
    }

    private static void vehicles() {
        // 285: `транспорт` → `c` (не создавать) или пусто.
        EventTable.on(285, c -> {
            Vehicle v = vehicle(c);
            return v == null ? "" : c.cancel(new VehicleCreateEvent(v));
        }, VehicleCreateEvent.getHandlerList());
        // 286: `транспорт атакующий урон` → `c`, пусто или новый урон.
        EventTable.on(286, c -> {
            Vehicle v = vehicle(c);
            if (v == null) {
                return "";
            }
            var e = new VehicleDamageEvent(v, Events.source("minecraft:player_attack"), c.entity(1), c.d(2));
            if (c.call(e)) {
                return "c";
            }
            return e.getDamage() == c.d(2) ? "" : Double.toString(e.getDamage());
        }, VehicleDamageEvent.getHandlerList());
        EventTable.on(287, c -> {
            Vehicle v = vehicle(c);
            return v == null ? "" : c.cancel(new VehicleDestroyEvent(v, Events.source("minecraft:player_attack"), c.entity(1)));
        }, VehicleDestroyEvent.getHandlerList());
        // 288: строки `транспорт fx fy fz fyaw fpitch tx ty tz tyaw tpitch` пачкой за тик.
        EventTable.on(288, c -> {
            for (int i = 0; i < c.lines(); i++) {
                String[] f = c.line(i).split(" ");
                if (f.length == 11 && c.entity(f[0]) instanceof Vehicle v) {
                    c.call(new VehicleMoveEvent(v, location(c, f, 1), location(c, f, 6)));
                }
            }
            return "";
        }, VehicleMoveEvent.getHandlerList());
        // 289: транспорт по строке, пачкой за тик.
        EventTable.on(289, c -> {
            for (int i = 0; i < c.lines(); i++) {
                if (c.entity(c.line(i)) instanceof Vehicle v) {
                    c.call(new VehicleUpdateEvent(v));
                }
            }
            return "";
        }, VehicleUpdateEvent.getHandlerList());
        // 292: `рамка|картина ПРИЧИНА` → `c` или пусто (не от удара игрока).
        EventTable.on(292, c -> {
            Hanging h = as(Hanging.class, c.entity(0));
            if (h == null) {
                return "";
            }
            var old = new org.bukkit.event.hanging.HangingBreakEvent(h,
                    c.of(org.bukkit.event.hanging.HangingBreakEvent.RemoveCause.class, 1));
            boolean cancelled = c.call(old);
            var broke = new io.papermc.paper.event.entity.EntityBreakEvent(h,
                    c.of(io.papermc.paper.event.entity.EntityBreakEvent.RemoveCause.class, 1));
            broke.setCancelled(cancelled);
            return c.cancel(broke);
        }, org.bukkit.event.hanging.HangingBreakEvent.getHandlerList(),
                io.papermc.paper.event.entity.EntityBreakEvent.getHandlerList());
    }

    private static Location location(EventTable.Ctx c, String[] f, int i) {
        return new Location(c.world(), Double.parseDouble(f[i]), Double.parseDouble(f[i + 1]),
                Double.parseDouble(f[i + 2]), Float.parseFloat(f[i + 3]), Float.parseFloat(f[i + 4]));
    }

    private static void world() {
        // 295: строки `x z` выгружаемых чанков.
        EventTable.on(295, c -> {
            for (int i = 0; i < c.lines(); i++) {
                String[] f = c.line(i).split(" ");
                if (f.length == 2) {
                    var chunk = ChunkImpl.api(c.world, Integer.parseInt(f[0]), Integer.parseInt(f[1]));
                    c.call(new ChunkUnloadEvent(chunk));
                }
            }
            return "";
        }, ChunkUnloadEvent.getHandlerList());
        // 351: строки `x z токен…`; сущности ещё в мире.
        EventTable.on(351, c -> {
            for (int i = 0; i < c.lines(); i++) {
                String[] f = c.line(i).split(" ");
                List<org.bukkit.entity.Entity> list = new java.util.ArrayList<>();
                for (int k = 2; k < f.length; k++) {
                    var e = c.entity(f[k]);
                    if (e != null) {
                        list.add(e);
                    }
                }
                c.call(new org.bukkit.event.world.EntitiesUnloadEvent(
                        ChunkImpl.api(c.world, Integer.parseInt(f[0]), Integer.parseInt(f[1])), list));
            }
            return "";
        }, org.bukkit.event.world.EntitiesUnloadEvent.getHandlerList());
        // 354: `мир x y z yaw pitch новичок` → место появления; игрока в мире ещё нет.
        EventTable.on(354, c -> {
            org.bukkit.World w = org.bukkit.Bukkit.getWorld(org.bukkit.NamespacedKey.fromString(c.f(0)));
            var at = new org.bukkit.Location(w, c.d(1), c.d(2), c.d(3), c.fl(4), c.fl(5));
            at = LoginEvents.initialSpawn(c.server, c.id, at, c.b(6));
            var to = at.getWorld() == null ? w : at.getWorld();
            return to.getKey() + " " + at.getX() + " " + at.getY() + " " + at.getZ() + " " + at.getYaw() + " "
                    + at.getPitch();
        }, io.papermc.paper.event.player.AsyncPlayerSpawnLocationEvent.getHandlerList(),
                org.spigotmc.event.player.PlayerSpawnLocationEvent.getHandlerList());
        // 352: `x y z срок` и ингредиент → срок.
        EventTable.on(352, c -> {
            var e = new org.bukkit.event.block.BrewingStartEvent(c.world().getBlockAt(c.i(0), c.i(1), c.i(2)),
                    c.stackOrAir(1), c.i(3));
            c.call(e);
            return e.getBrewingTime() + " " + e.getRecipeBrewTime();
        }, org.bukkit.event.block.BrewingStartEvent.getHandlerList());
        EventTable.on(296, c -> {
            c.call(new ChunkPopulateEvent(ChunkImpl.api(c.world, c.i(0), c.i(1))));
            return "";
        }, ChunkPopulateEvent.getHandlerList());
        EventTable.on(299, c -> {
            c.call(new WorldSaveEvent(c.world()));
            return "";
        }, WorldSaveEvent.getHandlerList());
        // 300: `ПРИЧИНА тики` → `c`, пусто или новое число тиков.
        EventTable.on(300, c -> {
            var e = new TimeSkipEvent(c.world(), c.of(ClockTimeSkipEvent.SkipReason.class, 0),
                    Long.parseLong(c.f(1)));
            if (c.call(e)) {
                return "c";
            }
            return e.getSkipAmount() == Long.parseLong(c.f(1)) ? "" : Long.toString(e.getSkipAmount());
        }, TimeSkipEvent.getHandlerList(), ClockTimeSkipEvent.getHandlerList());
        // 301: `сущность ПРИЧИНА` и блоки `x y z состояние` → `c` или пусто.
        EventTable.on(301, c -> c.cancel(new PortalCreateEvent(states(c, 1), c.world(), c.entity(0),
                c.of(PortalCreateEvent.CreateReason.class, 1))), PortalCreateEvent.getHandlerList());
        // 302: `x y z` природной молнии → `c` или пусто.
        EventTable.on(302, c -> c.cancel(new org.bukkit.event.weather.LightningStrikeEvent(c.world(),
                (org.bukkit.entity.LightningStrike) new LightningStrikeImpl(c.world, c.block(0).getLocation(), false).api,
                org.bukkit.event.weather.LightningStrikeEvent.Cause.WEATHER)),
                org.bukkit.event.weather.LightningStrikeEvent.getHandlerList());
        // 303: id новой карты.
        EventTable.on(303, c -> {
            c.call(new org.bukkit.event.server.MapInitializeEvent(MapViewImpl.of(c.i(0))));
            return "";
        }, org.bukkit.event.server.MapInitializeEvent.getHandlerList());
        // 313: строка рейда → `c`.
        EventTable.on(313, c -> {
            Player p = c.player();
            WorldImpl w = WorldImpl.of(c.world());
            return p == null ? "" : c.cancel(new org.bukkit.event.raid.RaidTriggerEvent(
                    RaidImpl.of(w, c.line(0)), c.world(), p));
        }, org.bukkit.event.raid.RaidTriggerEvent.getHandlerList());
        // 314: `WAVE|FINISH|STOP причина|-`, строка рейда.
        EventTable.on(314, c -> {
            var raid = RaidImpl.of(WorldImpl.of(c.world()), c.line(1));
            switch (c.f(0)) {
                case "WAVE" -> {
                    var all = raid.getRaiders();
                    var leader = all.stream().filter(org.bukkit.entity.Raider::isPatrolLeader).findFirst().orElse(null);
                    c.call(new org.bukkit.event.raid.RaidSpawnWaveEvent(raid, c.world(), leader, all));
                }
                case "FINISH" -> {
                    List<Player> winners = new ArrayList<>();
                    for (var id : raid.getHeroes()) {
                        Player hero = org.bukkit.Bukkit.getPlayer(id);
                        if (hero != null) {
                            winners.add(hero);
                        }
                    }
                    c.call(new org.bukkit.event.raid.RaidFinishEvent(raid, c.world(), winners));
                }
                default -> c.call(new org.bukkit.event.raid.RaidStopEvent(raid, c.world(),
                        c.of(org.bukkit.event.raid.RaidStopEvent.Reason.class, 1)));
            }
            return "";
        }, org.bukkit.event.raid.RaidSpawnWaveEvent.getHandlerList(),
                org.bukkit.event.raid.RaidFinishEvent.getHandlerList(),
                org.bukkit.event.raid.RaidStopEvent.getHandlerList());
        // 315: `таблица B x y z|токен` и стопки → `c`, пусто или новые стопки.
        EventTable.on(315, c -> {
            List<ItemStack> loot = new ArrayList<>();
            for (int i = 1; i < c.lines(); i++) {
                loot.add(c.stackOrAir(i));
            }
            Player p = c.player();
            Object holder = c.f(1).equals("B") ? c.block(2).getState(false) : c.entity(1);
            org.bukkit.Location at = c.f(1).equals("B") ? c.block(2).getLocation()
                    : holder instanceof org.bukkit.entity.Entity cart ? cart.getLocation() : c.world().getSpawnLocation();
            var e = new org.bukkit.event.world.LootGenerateEvent(c.world(), p,
                    holder instanceof org.bukkit.inventory.InventoryHolder h ? h : null, TileNbt.lootTable(c.f(0)),
                    new org.bukkit.loot.LootContext.Builder(at).lootedEntity(p).build(), loot, false);
            if (c.call(e)) {
                return "c";
            }
            boolean same = e.getLoot().size() == c.lines() - 1;
            for (int i = 0; same && i < e.getLoot().size(); i++) {
                same = EventTable.line(e.getLoot().get(i)).equals(c.line(i + 1));
            }
            return same ? "" : lines(e.getLoot());
        }, org.bukkit.event.world.LootGenerateEvent.getHandlerList());
        // 316: `токен сила` → `c`.
        EventTable.on(316, c -> c.entity(0) instanceof org.bukkit.entity.AbstractHorse horse
                ? c.cancel(new org.bukkit.event.entity.HorseJumpEvent(horse, c.fl(1))) : "",
                org.bukkit.event.entity.HorseJumpEvent.getHandlerList());
        // 317: `токен вид x y z` → `c`.
        EventTable.on(317, c -> c.entity(0) == null ? "" : c.cancel(new org.bukkit.event.entity.EntityPortalEnterEvent(
                c.entity(0), c.block(2).getLocation(), c.of(org.bukkit.PortalType.class, 1))),
                org.bukkit.event.entity.EntityPortalEnterEvent.getHandlerList());
        // 318: `токен профессия причина` → `c` или профессия.
        EventTable.on(318, c -> {
            var job = org.bukkit.Registry.VILLAGER_PROFESSION.get(NamespacedKey.fromString(c.f(1)));
            if (!(c.entity(0) instanceof org.bukkit.entity.Villager v) || job == null) {
                return "";
            }
            var e = new org.bukkit.event.entity.VillagerCareerChangeEvent(v, job,
                    c.of(org.bukkit.event.entity.VillagerCareerChangeEvent.ChangeReason.class, 2));
            return c.call(e) ? "c" : e.getProfession().getKey().toString();
        }, org.bukkit.event.entity.VillagerCareerChangeEvent.getHandlerList());
        // 319: `токен` и сделка → `c`, пусто или сделка.
        EventTable.on(319, c -> {
            var v = Trades.villager(c, 0);
            if (v == null) {
                return "";
            }
            var recipe = Trades.recipe(c, 1);
            var e = new org.bukkit.event.entity.VillagerAcquireTradeEvent(v, recipe);
            if (c.call(e) || e.getRecipe().getIngredients().isEmpty()) {
                return "c";
            }
            return Trades.lines(e.getRecipe());
        }, org.bukkit.event.entity.VillagerAcquireTradeEvent.getHandlerList());
        // 320: `токен` и сделка → `c` или `uses опыт`.
        EventTable.on(320, c -> {
            var v = Trades.villager(c, 0);
            Player p = c.player();
            if (v == null || p == null) {
                return "";
            }
            var recipe = Trades.recipe(c, 1);
            var e = new io.papermc.paper.event.player.PlayerTradeEvent(p, v, recipe,
                    recipe.hasExperienceReward(), true);
            return c.call(e) ? "c" : (e.willIncreaseTradeUses() ? "1 " : "0 ") + (e.isRewardingExp() ? "1" : "0");
        }, io.papermc.paper.event.player.PlayerPurchaseEvent.getHandlerList());
        // 321: команда и сообщение JSON → `-`, пусто или JSON.
        EventTable.on(321, c -> {
            Player p = c.player();
            if (p == null) {
                return "";
            }
            var gson = net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson();
            var e = new org.bukkit.event.command.UnknownCommandEvent(
                    LifecycleCommands.source(p),
                    c.line(0), gson.deserialize(c.line(1)));
            c.call(e);
            return e.message() == null ? "-" : gson.serialize(e.message());
        }, org.bukkit.event.command.UnknownCommandEvent.getHandlerList());
        // 304: прежняя точка возрождения мира `x y z`.
        EventTable.on(304, c -> {
            c.call(new SpawnChangeEvent(c.world(), c.at(0)));
            return "";
        }, SpawnChangeEvent.getHandlerList());
        // 305: новый номер сложности.
        EventTable.on(305, c -> {
            var difficulty = org.bukkit.Difficulty.getByValue(c.i(0));
            c.call(new io.papermc.paper.event.world.WorldDifficultyChangeEvent(c.world(), null, difficulty));
            return "";
        }, io.papermc.paper.event.world.WorldDifficultyChangeEvent.getHandlerList());
        // 306: `правило значение`, игрок события — отправитель (нулевой — консоль).
        EventTable.on(306, c -> {
            NamespacedKey key = NamespacedKey.fromString(c.f(0));
            var rule = key == null ? null : org.bukkit.Registry.GAME_RULE.get(key);
            if (rule == null) {
                return "";
            }
            Player p = c.player();
            var e = new io.papermc.paper.event.world.WorldGameRuleChangeEvent(c.world(),
                    p != null ? p : c.server.api.getConsoleSender(), rule, c.f(1));
            if (c.call(e)) {
                return "c";
            }
            return e.getValue().equals(c.f(1)) ? "" : e.getValue();
        }, io.papermc.paper.event.world.WorldGameRuleChangeEvent.getHandlerList());
    }

    /** Имя из запроса; тег раскрывается, если реестр его знает. */
    private static List<org.bukkit.generator.structure.Structure> structures(String name) {
        boolean tag = name.startsWith("#");
        var key = org.bukkit.NamespacedKey.fromString(tag ? name.substring(1) : name);
        if (key == null) {
            return List.of();
        }
        if (!tag) {
            var one = org.bukkit.Registry.STRUCTURE.get(key);
            return one == null ? List.of() : List.of(one);
        }
        return List.of();
    }
}
