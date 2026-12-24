package dev.chunkwake.bridge;

import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.Merchant;
import org.bukkit.inventory.view.builder.InventoryViewBuilder;
import org.bukkit.inventory.view.builder.LocationInventoryViewBuilder;
import org.bukkit.inventory.view.builder.MerchantInventoryViewBuilder;

/** Окна по {@code MenuType}: создаются закрытыми, показывает их {@code openInventory(view)}. */
final class Menus {
    private Menus() { }

    static InventoryView create(String menu, HumanEntity who, Component title, Location at, Merchant merchant,
            boolean force) {
        PlayerImpl p = PlayerImpl.of(who);
        if (menu.startsWith("generic_9x")) {
            return plugin(p, InventoryType.CHEST, 9 * (menu.charAt(10) - '0'), title);
        }
        InventoryType type = switch (menu) {
            case "generic_3x3" -> InventoryType.DISPENSER;
            case "hopper" -> InventoryType.HOPPER;
            case "shulker_box" -> InventoryType.SHULKER_BOX;
            case "crafting" -> InventoryType.WORKBENCH;
            case "enchantment" -> InventoryType.ENCHANTING;
            case "cartography_table" -> InventoryType.CARTOGRAPHY;
            case "anvil", "grindstone", "loom", "smithing", "stonecutter", "merchant" ->
                    InventoryType.valueOf(menu.toUpperCase(java.util.Locale.ROOT));
            default -> throw new UnsupportedOperationException("chunkwake: MenuType " + menu);
        };
        switch (type) {
            case DISPENSER, HOPPER, SHULKER_BOX -> {
                return plugin(p, type, type.getDefaultSize(), title);
            }
            default -> { }
        }
        var top = new ViewImpl.BlockTop(p, type, new org.bukkit.inventory.ItemStack[type.getDefaultSize()], at, "");
        top.merchant = merchant;
        Component shown = title != null ? title : PlayerImpl.stationTitle(type);
        ViewImpl view = new ViewImpl(p, ViewImpl.blockTop(top), type, shown, top);
        view.merchant = merchant;
        view.opener = type == InventoryType.MERCHANT
                ? () -> p.openMerchant(merchant != null ? merchant : VirtualMerchant.create(shown).api, shown)
                : () -> p.openStation(type, at, force, shown);
        return view.api;
    }

    private static InventoryView plugin(PlayerImpl p, InventoryType type, int size, Component title) {
        var inv = PluginInventory.create(null, type, size, title);
        return new ViewImpl(p, inv, type, ((PluginInventory) Stub.impl(inv)).title).api;
    }

    static Object builder(String menu) {
        Builder b = new Builder(menu);
        Class<?> face = switch (menu) {
            case "merchant" -> MerchantInventoryViewBuilder.class;
            case "crafting", "enchantment", "anvil", "grindstone", "loom", "smithing", "stonecutter",
                    "cartography_table" -> LocationInventoryViewBuilder.class;
            default -> InventoryViewBuilder.class;
        };
        b.api = Stub.ofAll(new Class<?>[] {face}, b);
        return b.api;
    }

    static final class Builder {
        private final String menu;
        private Object api;
        private Component title;
        private Location at;
        private Merchant merchant;
        private boolean reachable;

        Builder(String menu) { this.menu = menu; }

        public Object title(Component t) {
            title = t;
            return api;
        }

        public Object location(Location l) {
            at = l == null ? null : l.clone();
            return api;
        }

        public Object merchant(Merchant m) {
            merchant = m;
            return api;
        }

        public Object checkReachable(boolean check) {
            reachable = check;
            return api;
        }

        public Object copy() {
            Object other = builder(menu);
            Builder b = (Builder) Stub.impl(other);
            b.title = title;
            b.at = at;
            b.merchant = merchant;
            b.reachable = reachable;
            return other;
        }

        public InventoryView build(HumanEntity who) { return create(menu, who, title, at, merchant, !reachable); }
    }
}
