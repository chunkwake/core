package dev.chunkwake.bridge;

import io.papermc.paper.event.player.PlayerLoomPatternSelectEvent;
import io.papermc.paper.event.player.PlayerNameEntityEvent;
import io.papermc.paper.event.player.PlayerStonecutterRecipeSelectEvent;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.inventory.FurnaceExtractEvent;
import org.bukkit.event.inventory.InventoryCreativeEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.PrepareAnvilEvent;
import org.bukkit.event.inventory.PrepareItemCraftEvent;
import org.bukkit.event.inventory.PrepareSmithingEvent;
import org.bukkit.event.inventory.TradeSelectEvent;
import org.bukkit.inventory.AnvilInventory;
import org.bukkit.inventory.CraftingInventory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.LoomInventory;
import org.bukkit.inventory.MerchantInventory;
import org.bukkit.inventory.SmithingInventory;
import org.bukkit.inventory.StonecutterInventory;
import org.bukkit.inventory.StonecuttingRecipe;
import org.bukkit.inventory.view.AnvilView;
import org.bukkit.inventory.view.MerchantView;

/**
 * События окон: номера 150–159 {@code live::Event}. Инвентарь события — копия
 * слотов окна: правка результата уходит ответом, остальное не переносится.
 */
@SuppressWarnings({"deprecation", "removal"})
final class PlayerEventTable2 {
    private PlayerEventTable2() {}

    static void register() {
        // PrepareItemCraftEvent: `размер рецепт ремонт`, результат и матрица → пусто или `i <стопка>`.
        // 348: `токен снаряда`, предмет → `c` или `k` (предмет не тратить).
        PlayerEventTable.on(348, (c, p) -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.Projectile shot)) {
                return "";
            }
            var e = new com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent(p, c.stackOrAir(1), shot);
            return c.call(e) ? "c" : e.shouldConsume() ? "" : "k";
        }, com.destroystokyo.paper.event.player.PlayerLaunchProjectileEvent.getHandlerList());
        PlayerEventTable.on(150, (c, p) -> {
            int size = c.i(0);
            ItemStack[] items = slots(c, 1 + size * size);
            String id = c.f(1);
            var top = new CraftTop((PlayerImpl) c.impl(), items, id);
            var inv = Stub.of(CraftingInventory.class, top);
            var type = size == 2 ? InventoryType.CRAFTING : InventoryType.WORKBENCH;
            var view = new ViewImpl((PlayerImpl) c.impl(), inv, type, title(type));
            String before = EventTable.line(top.getResult());
            c.call(new PrepareItemCraftEvent(inv, view.api, c.b(2)));
            return changed(before, top.getResult());
        }, PrepareItemCraftEvent.getHandlerList());
        // PrepareAnvilEvent: `цена имя(JSON)`, два входа и результат → пусто или `цена`, стопка.
        PlayerEventTable.on(151, (c, p) -> {
            ItemStack[] items = slots(c, 3);
            var impl = (PlayerImpl) c.impl();
            var top = new Top(impl, InventoryType.ANVIL, items, 2);
            var inv = Stub.of(AnvilInventory.class, top);
            var anvil = new Anvil(impl, inv, c.i(0), c.line(0).substring(c.line(0).indexOf(' ') + 1));
            AnvilView view = Stub.of(AnvilView.class, anvil);
            var e = new PrepareAnvilEvent(view, items[2]);
            c.call(e);
            String result = EventTable.line(Events.prepared(org.bukkit.Bukkit.getPluginManager(), view, e.getResult()));
            return result.equals(c.line(3)) && anvil.cost == c.i(0) ? "" : anvil.cost + "\n" + result;
        }, PrepareAnvilEvent.getHandlerList(),
                com.destroystokyo.paper.event.inventory.PrepareResultEvent.getHandlerList());
        PlayerEventTable.on(152, (c, p) -> {
            ItemStack[] items = slots(c, 4);
            var impl = (PlayerImpl) c.impl();
            var inv = Stub.of(SmithingInventory.class, new Top(impl, InventoryType.SMITHING, items, 3));
            var view = new ViewImpl(impl, inv, InventoryType.SMITHING, title(InventoryType.SMITHING));
            var e = new PrepareSmithingEvent(view.api, items[3]);
            c.call(e);
            String result = EventTable.line(
                    Events.prepared(org.bukkit.Bukkit.getPluginManager(), view.api, e.getResult()));
            return result.equals(c.line(4)) ? "" : "i " + result;
        }, PrepareSmithingEvent.getHandlerList(),
                com.destroystokyo.paper.event.inventory.PrepareResultEvent.getHandlerList());
        // InventoryCreativeEvent: `слот`, курсор → `c`, пусто или `i <стопка>`.
        PlayerEventTable.on(153, (c, p) -> {
            var impl = (PlayerImpl) c.impl();
            int raw = c.i(0);
            var top = new Top(impl, InventoryType.CRAFTING, new ItemStack[5], 0);
            var view = new ViewImpl(impl, Stub.of(CraftingInventory.class, top), InventoryType.CREATIVE,
                    Component.translatable("container.creative"));
            var slot = raw < 0 ? InventoryType.SlotType.OUTSIDE
                    : raw >= 36 && raw <= 45 ? InventoryType.SlotType.QUICKBAR
                    : raw >= 5 && raw <= 8 ? InventoryType.SlotType.ARMOR : InventoryType.SlotType.CONTAINER;
            var e = new InventoryCreativeEvent(view.api, slot, raw < 0 ? -999 : raw, c.stackOrAir(1));
            if (c.call(e)) {
                return "c";
            }
            String result = EventTable.line(e.getCursor());
            return result.equals(c.line(1)) ? "" : "i " + result;
        }, InventoryCreativeEvent.getHandlerList());
        // TradeSelectEvent: `номер` → `c` или пусто.
        PlayerEventTable.on(154, (c, p) -> {
            var impl = (PlayerImpl) c.impl();
            var inv = Stub.of(MerchantInventory.class,
                    new Top(impl, InventoryType.MERCHANT, new ItemStack[3], 2));
            MerchantView view = Stub.of(MerchantView.class,
                    new ViewImpl(impl, inv, InventoryType.MERCHANT, title(InventoryType.MERCHANT)));
            return c.cancel(new TradeSelectEvent(view, c.i(0)));
        }, TradeSelectEvent.getHandlerList());
        // FurnaceExtractEvent: `x y z предмет число опыт` → новый опыт или пусто.
        PlayerEventTable.on(155, (c, p) -> {
            var e = new FurnaceExtractEvent(p, c.block(0), StackImpl.of(c.f(3), c.i(4)), c.i(4), c.i(5));
            c.call(e);
            return e.getExpToDrop() == c.i(5) ? "" : Integer.toString(e.getExpToDrop());
        }, FurnaceExtractEvent.getHandlerList());
        // Выбор рецепта камнереза: `id рецепта`, вход и результат → `c` или пусто.
        PlayerEventTable.on(156, (c, p) -> {
            ItemStack[] items = slots(c, 2);
            var inv = Stub.of(StonecutterInventory.class,
                    new Top((PlayerImpl) c.impl(), InventoryType.STONECUTTER, items, 1));
            if (items[0] == null || items[1] == null) {
                return "";
            }
            var recipe = new StonecuttingRecipe(NamespacedKey.fromString(c.f(0)), items[1], items[0].getType());
            return c.cancel(new PlayerStonecutterRecipeSelectEvent(p, inv, recipe));
        }, PlayerStonecutterRecipeSelectEvent.getHandlerList());
        PlayerEventTable.on(157, (c, p) -> {
            var pattern = io.papermc.paper.registry.RegistryAccess.registryAccess()
                    .getRegistry(io.papermc.paper.registry.RegistryKey.BANNER_PATTERN)
                    .get(NamespacedKey.fromString(c.f(0)));
            if (pattern == null) {
                return "";
            }
            var inv = Stub.of(LoomInventory.class,
                    new Top((PlayerImpl) c.impl(), InventoryType.LOOM, slots(c, 4), 3));
            return c.cancel(new PlayerLoomPatternSelectEvent(p, inv, pattern));
        }, PlayerLoomPatternSelectEvent.getHandlerList());
        // PlayerNameEntityEvent: `сущность`, имя JSON → `c`, пусто или `1|0`, новое имя.
        PlayerEventTable.on(159, (c, p) -> {
            if (!(c.entity(0) instanceof LivingEntity target)) {
                return "";
            }
            Component name = c.component(1);
            var e = new PlayerNameEntityEvent(p, target, name, true);
            if (c.call(e)) {
                return "c";
            }
            return java.util.Objects.equals(e.getName(), name) && e.isPersistent()
                    ? "" : (e.isPersistent() ? 1 : 0) + "\n" + (e.getName() == null ? "-" : EventTable.json(e.getName()));
        }, PlayerNameEntityEvent.getHandlerList());
    }

    private static Component title(InventoryType type) {
        return type.defaultTitle();
    }

    /** Стопки строк аргумента начиная с первой (нулевая — заголовок). */
    private static ItemStack[] slots(EventTable.Ctx c, int n) {
        ItemStack[] items = new ItemStack[n];
        for (int i = 0; i < n; i++) {
            items[i] = c.stack(1 + i);
        }
        return items;
    }

    private static String changed(String before, ItemStack now) {
        String after = EventTable.line(now);
        return after.equals(before) ? "" : "i " + after;
    }

    /** Верх окна с ячейкой результата. */
    static class Top extends ViewImpl.BlockTop {
        private final int result;

        Top(PlayerImpl p, InventoryType type, ItemStack[] items, int result) {
            super(p, type, items, (Location) null, "");
            this.result = result;
        }

        public ItemStack getResult() { return getItem(result); }
        public void setResult(ItemStack s) { setItem(result, s); }
    }

    /** {@code CraftingInventory}: результат в нулевой ячейке, за ним матрица. */
    static final class CraftTop extends Top {
        private final String recipe;

        CraftTop(PlayerImpl p, ItemStack[] items, String recipe) {
            super(p, items.length == 5 ? InventoryType.CRAFTING : InventoryType.WORKBENCH, items, 0);
            this.recipe = recipe;
        }

        public ItemStack[] getMatrix() {
            return java.util.Arrays.copyOfRange(getContents(), 1, getSize());
        }

        public void setMatrix(ItemStack[] m) {
            for (int i = 1; i < getSize(); i++) {
                setItem(i, i - 1 < m.length ? m[i - 1] : null);
            }
        }

        public org.bukkit.inventory.Recipe getRecipe() {
            return recipe.equals("-") ? null : Recipes.get(NamespacedKey.fromString(recipe));
        }
    }

    /** {@code AnvilView}: цена меняется плагином и уходит ответом. */
    static final class Anvil {
        private final PlayerImpl player;
        private final AnvilInventory top;
        private final String rename;
        int cost;
        private int materials;
        private int maximum = 40;

        Anvil(PlayerImpl player, AnvilInventory top, int cost, String rename) {
            this.player = player;
            this.top = top;
            this.cost = cost;
            this.rename = rename.equals("-") ? "" : rename;
        }

        public AnvilInventory getTopInventory() { return top; }
        public org.bukkit.inventory.Inventory getBottomInventory() { return player.api.getInventory(); }
        public org.bukkit.entity.HumanEntity getPlayer() { return player.api; }
        public InventoryType getType() { return InventoryType.ANVIL; }
        public String getRenameText() { return rename; }
        public int getRepairCost() { return cost; }
        public void setRepairCost(int value) { cost = value; }
        public int getRepairItemCountCost() { return materials; }
        public void setRepairItemCountCost(int value) { materials = value; }
        public int getMaximumRepairCost() { return maximum; }
        public void setMaximumRepairCost(int value) { maximum = value; }
        public ItemStack getItem(int raw) { return raw >= 0 && raw < 3 ? top.getItem(raw) : null; }
        public void setItem(int raw, ItemStack s) {
            if (raw >= 0 && raw < 3) {
                top.setItem(raw, s);
            }
        }
    }
}
