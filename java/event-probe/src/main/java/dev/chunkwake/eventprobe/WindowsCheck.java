package dev.chunkwake.eventprobe;

import io.papermc.paper.event.player.PlayerPurchaseEvent;
import java.util.ArrayList;
import java.util.List;
import java.util.Objects;
import java.util.function.Consumer;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.block.Chest;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BlockBreakEvent;
import org.bukkit.event.block.BlockPlaceEvent;
import org.bukkit.event.inventory.InventoryClickEvent;
import org.bukkit.event.inventory.InventoryCloseEvent;
import org.bukkit.event.inventory.InventoryOpenEvent;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Merchant;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.inventory.MenuType;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.plugin.Plugin;

/** Окна от плагина; клики делает бот {@code windows_probe} командой {@code eventprobe win …}. */
final class WindowsCheck implements Listener {
    private final Consumer<String> out;
    private final List<String> events = new ArrayList<>();
    private static final NamespacedKey MARK = new NamespacedKey("eventprobe", "mark");
    private org.bukkit.Location deathAt;
    private Merchant merchant;
    private Inventory first;
    private Inventory second;
    private int total;
    private int bad;

    WindowsCheck(Plugin plugin, Consumer<String> out) {
        this.out = out;
        Bukkit.getPluginManager().registerEvents(this, plugin);
    }

    private void same(String what, Object want, Object got) {
        total++;
        boolean ok = Objects.equals(want, got);
        bad += ok ? 0 : 1;
        out.accept((ok ? "ok " : "BAD ") + what + (ok ? "" : ": ждали " + want + ", получили " + got));
    }

    private String name(Inventory inv) {
        return inv == first || inv.equals(first) ? "A" : inv.equals(second) ? "B" : inv.getType().name();
    }

    /** Лут в сундук кладут при открытии: сундук узнают по своей метке. */
    private void fill(InventoryOpenEvent e) {
        if (!(e.getInventory().getHolder() instanceof Chest chest)
                || !"loot".equals(chest.getPersistentDataContainer().get(MARK, PersistentDataType.STRING))) {
            return;
        }
        events.add("marked " + (chest.getBlock().getY() == 100));
        chest.getPersistentDataContainer().set(MARK, PersistentDataType.STRING, "opened");
        chest.update(true, false);
        e.getInventory().setItem(13, new ItemStack(Material.DIAMOND, 3));
    }

    /** Постройка из двух блоков пропадает целиком прямо в событии. */
    @EventHandler public void on(BlockPlaceEvent e) {
        if (e.getBlockPlaced().getType() == Material.CARVED_PUMPKIN
                && e.getBlockAgainst().getType() == Material.HAY_BLOCK) {
            e.getBlockAgainst().setType(Material.AIR);
            e.getBlockPlaced().setType(Material.AIR);
            events.add("built");
        }
        // К событию блок уже в мире: по нему узнают постройки, в него пишут метки.
        var here = e.getPlayer().getWorld().getBlockAt(e.getBlockPlaced().getLocation());
        if (here.getType() == Material.BARREL && here.getState() instanceof org.bukkit.block.Barrel barrel) {
            barrel.getPersistentDataContainer().set(MARK, PersistentDataType.STRING, "placed");
            barrel.update();
        }
        if (here.getType() == Material.TNT) {
            events.add("replaced " + e.getBlockReplacedState().getType());
            e.setCancelled(true);
        }
    }

    /** Запрет ломать действует в том мире, где стоит игрок. */
    @EventHandler public void on(BlockBreakEvent e) {
        var type = e.getBlock().getType();
        if (type == Material.SPONGE) {
            events.add("break " + e.getBlock().getWorld().equals(e.getPlayer().getWorld())
                    + " " + e.getBlock().getWorld().getKey().getKey());
            e.setCancelled(true);
        } else if (type == Material.DIAMOND_ORE) {
            events.add("ore exp " + (e.getExpToDrop() >= 3 && e.getExpToDrop() <= 7));
            e.setDropItems(false);
            e.setExpToDrop(0);
        }
    }

    @EventHandler public void on(InventoryOpenEvent e) {
        fill(e);
        events.add("open " + name(e.getInventory()));
        if (e.getInventory().equals(second)) {
            e.titleOverride(Component.text("Другой заголовок"));
        }
    }
    @EventHandler public void on(InventoryCloseEvent e) {
        events.add("close " + name(e.getInventory()) + " " + e.getReason());
    }
    @EventHandler public void on(PlayerPurchaseEvent e) {
        events.add("buy " + e.getTrade().getResult().getType() + " " + e.getMerchant().equals(merchant));
    }
    @EventHandler public void on(InventoryClickEvent e) {
        if (e.getInventory().equals(first)) {
            e.setCancelled(true);
            e.getWhoClicked().closeInventory();
        }
    }

    void run(Player p, String[] args) {
        switch (args[1]) {
            case "workbench" -> {
                var view = p.openWorkbench(null, true);
                same("окно верстака", InventoryType.WORKBENCH, view.getType());
                same("открыто сразу", InventoryType.WORKBENCH, p.getOpenInventory().getType());
                same("без блока и без force — нет", null, p.openAnvil(null, false));
            }
            case "anvil" -> {
                var view = MenuType.ANVIL.create(p, Component.text("Кузня"));
                same("вид ещё не открыт", InventoryType.CRAFTING, p.getOpenInventory().getType());
                p.openInventory(view);
                same("наковальня из MenuType", InventoryType.ANVIL, p.getOpenInventory().getType());
                same("тип меню", MenuType.ANVIL, p.getOpenInventory().getMenuType());
            }
            case "merchant" -> {
                merchant = Bukkit.createMerchant(Component.text("Лавка"));
                MerchantRecipe r = new MerchantRecipe(new ItemStack(Material.DIAMOND), 0, 3, true);
                r.addIngredient(new ItemStack(Material.EMERALD, 2));
                merchant.setRecipes(List.of(r));
                same("сделок", 1, merchant.getRecipeCount());
                same("окно торговли", InventoryType.MERCHANT, p.openMerchant(merchant, true).getType());
            }
            case "paid" -> {
                same("оплата легла в окно", new ItemStack(Material.EMERALD, 5), p.getOpenInventory().getItem(0));
                same("пояс пуст", null, p.getInventory().getItem(0));
            }
            case "sold" -> {
                same("продано", 1, merchant.getRecipe(0).getUses());
                same("событие покупки", true, events.contains("buy DIAMOND true"));
                same("торговля закрыта", false, merchant.isTrading());
            }
            case "invsee" -> same("чужой инвентарь", true,
                    p.openInventory(Bukkit.getPlayerExact(args[2]).getInventory()) != null);
            case "chest" -> {
                var block = p.getWorld().getBlockAt(0, 160, 0);
                block.setType(Material.CHEST);
                ((Chest) block.getState()).getInventory().setItem(4, new ItemStack(Material.GOLD_INGOT, 7));
                same("окно сундука", InventoryType.CHEST,
                        p.openInventory(((Chest) block.getState()).getInventory()).getType());
            }
            case "mark" -> {
                events.clear();
                var block = p.getWorld().getBlockAt(200, 100, 203);
                block.setType(Material.CHEST);
                var chest = (Chest) block.getState();
                chest.getPersistentDataContainer().set(MARK, PersistentDataType.STRING, "loot");
                chest.update();
                p.getWorld().getBlockAt(202, 100, 203).setType(Material.HAY_BLOCK);
            }
            case "marked" -> {
                var chest = (Chest) p.getWorld().getBlockAt(200, 100, 203).getState();
                same("метка видна у владельца окна", true, events.contains("marked true"));
                same("новая метка сохранена", "opened",
                        chest.getPersistentDataContainer().get(MARK, PersistentDataType.STRING));
                same("остаток лута в блоке", new ItemStack(Material.DIAMOND, 3), chest.getInventory().getItem(13));
            }
            case "placed" -> {
                var world = p.getWorld();
                same("метка из события постановки", "placed",
                        world.getBlockAt(202, 100, 203).getState() instanceof org.bukkit.block.Barrel b
                                ? b.getPersistentDataContainer().get(MARK, PersistentDataType.STRING) : null);
                same("прежний блок в событии", true, events.contains("replaced SHORT_GRASS"));
                same("отмена вернула траву", Material.SHORT_GRASS, world.getBlockAt(203, 100, 203).getType());
            }
            case "broken" -> {
                var world = p.getWorld();
                same("ломка в своём мире", true, events.contains("break true the_nether"));
                same("губка цела", Material.SPONGE, world.getBlockAt(0, 101, 2).getType());
                var ore = world.getBlockAt(2, 101, 2);
                ore.setType(Material.DIAMOND_ORE);
                p.breakBlock(ore);
            }
            case "mined" -> {
                var ore = p.getWorld().getBlockAt(2, 101, 2);
                same("руда сломана", Material.AIR, ore.getType());
                same("опыт руды в событии", true, events.contains("ore exp true"));
                same("без дропа и опыта", 0, ore.getWorld().getNearbyEntities(ore.getLocation(), 4, 4, 4,
                        x -> !(x instanceof Player)).size());
            }
            case "built" -> {
                same("постройка собрана", true, events.contains("built"));
                same("сена нет", Material.AIR, p.getWorld().getBlockAt(202, 100, 203).getType());
                same("тыквы нет", Material.AIR, p.getWorld().getBlockAt(202, 101, 203).getType());
            }
            case "menus" -> {
                events.clear();
                first = Bukkit.createInventory(null, 9, Component.text("A"));
                second = Bukkit.createInventory(null, 18, Component.text("B"));
                first.setItem(0, new ItemStack(Material.NETHERITE_INGOT, 5));
                p.openInventory(first);
                same("зритель A", 1, first.getViewers().size());
                p.openInventory(second);
                same("A закрыт при открытии B", List.of("open A", "close A OPEN_NEW", "open B"), events);
                same("зрителей A нет", 0, first.getViewers().size());
            }
            case "closed" -> {
                same("клиент закрыл B", "close B PLAYER", events.getLast());
                same("видов нет", InventoryType.CRAFTING, p.getOpenInventory().getType());
                events.clear();
                p.openInventory(first);
                p.openInventory(first);
                same("A поверх A", List.of("open A", "close A OPEN_NEW", "open A"), events);
            }
            case "clicked" -> {
                same("закрыто из клика", "close A PLUGIN", events.getLast());
                same("меню цело", 5, first.getItem(0).getAmount());
                same("закрытий всего", 2L, events.stream().filter(e -> e.startsWith("close")).count());
            }
            case "alive" -> {
                p.setLastDeathLocation(null);
                same("место смерти снято", null, p.getLastDeathLocation());
                deathAt = p.getLocation().toBlockLocation();
            }
            case "died" -> {
                var at = p.getLastDeathLocation();
                same("место смерти", deathAt.toVector(), at == null ? null : at.toVector());
                same("мир смерти", deathAt.getWorld(), at == null ? null : at.getWorld());
            }
            default -> out.accept("windows done " + total + " bad " + bad);
        }
    }
}
