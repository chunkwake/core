package dev.chunkwake.eventprobe;

import io.papermc.paper.event.entity.FishHookStateChangeEvent;
import io.papermc.paper.event.player.PlayerItemFrameChangeEvent;
import io.papermc.paper.event.player.PlayerTrackEntityEvent;
import io.papermc.paper.event.player.PlayerUntrackEntityEvent;
import io.papermc.paper.event.server.WhitelistStateUpdateEvent;
import io.papermc.paper.event.world.border.WorldBorderBoundsChangeEvent;
import io.papermc.paper.event.world.border.WorldBorderBoundsChangeFinishEvent;
import io.papermc.paper.event.world.border.WorldBorderCenterChangeEvent;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.ArmorStand;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Player;
import org.bukkit.entity.Pose;
import org.bukkit.event.EventHandler;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.block.TNTPrimeEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityPoseChangeEvent;
import org.bukkit.event.player.PlayerHideEntityEvent;
import org.bukkit.event.player.PlayerShowEntityEvent;
import org.bukkit.plugin.Plugin;

/** События, которые сами собой у бота не случаются: их вызывает проверка. */
final class MoreEventsCheck implements Listener {
    private final Plugin plugin;
    private final Player player;
    private final World world;
    private final SettingsCheck.Same same;
    private final List<String> seen = new ArrayList<>();
    private final Block tnt;
    private Cow cow;
    private ArmorStand masked;
    private double border;

    MoreEventsCheck(Plugin plugin, Player player, SettingsCheck.Same same) {
        this.plugin = plugin;
        this.player = player;
        this.world = player.getWorld();
        this.same = same;
        this.tnt = world.getBlockAt(-3, 151, -3);
    }

    @EventHandler public void on(PlayerTrackEntityEvent e) {
        if (e.getEntity().equals(masked)) {
            e.setCancelled(true);
        }
        note("track " + e.getEntity().getType());
    }
    @EventHandler public void on(PlayerUntrackEntityEvent e) { note("untrack " + e.getEntity().getType()); }
    @EventHandler public void on(PlayerHideEntityEvent e) { note("hide " + e.getEntity().getType()); }
    @EventHandler public void on(PlayerShowEntityEvent e) { note("show " + e.getEntity().getType()); }
    @EventHandler public void on(EntityPoseChangeEvent e) { note("pose " + e.getPose()); }
    @EventHandler public void on(FishHookStateChangeEvent e) { note("hook " + e.getNewHookState()); }
    @EventHandler public void on(PlayerItemFrameChangeEvent e) { note("frame " + e.getAction()); }
    @EventHandler public void on(WhitelistStateUpdateEvent e) {
        note("whitelist " + e.getPlayerProfile().getName() + " " + e.getStatus());
        e.setCancelled(e.getStatus() == WhitelistStateUpdateEvent.WhitelistStatus.ADDED);
    }
    @EventHandler public void on(WorldBorderBoundsChangeEvent e) {
        note("border " + e.getType());
        if (e.getNewSize() == 777) {
            e.setNewSize(888);
        }
    }
    @EventHandler public void on(WorldBorderBoundsChangeFinishEvent e) { note("border done " + e.getNewSize()); }
    @EventHandler public void on(WorldBorderCenterChangeEvent e) {
        note("center " + e.getNewCenter().getX());
        e.setCancelled(true);
    }
    @EventHandler public void on(TNTPrimeEvent e) {
        note("tnt " + e.getCause());
        e.setCancelled(true);
    }
    @EventHandler public void on(EntityDamageEvent e) {
        if (e.getEntity().equals(cow)) {
            note("hurt " + e.getCause());
        }
    }

    private void note(String line) {
        if (!seen.contains(line)) {
            seen.add(line);
        }
    }

    private void saw(String what, String line) { same.check(what, true, seen.contains(line)); }

    void start() {
        Bukkit.getPluginManager().registerEvents(this, plugin);
        Location near = player.getLocation().add(3, 0, 3);
        cow = world.spawn(near.clone().add(0, 0, 0), Cow.class, c -> c.setAI(false));
        world.getBlockAt(near.clone().add(0, 1, 0)).setType(Material.STONE);
        world.spawn(player.getLocation().add(1, 0, 0), ArmorStand.class, a -> masked = a);
        border = world.getWorldBorder().getSize();
        world.getWorldBorder().setSize(777);
        same.check("размер границы из события", 888.0, world.getWorldBorder().getSize());
        world.getWorldBorder().setSize(900, 1);
        double x = world.getWorldBorder().getCenter().getX();
        world.getWorldBorder().setCenter(50, 50);
        same.check("отмена держит центр", x, world.getWorldBorder().getCenter().getX());
        Bukkit.dispatchCommand(Bukkit.getConsoleSender(), "whitelist add ProbeGuest");
        same.check("отменённая запись белого списка", false, Bukkit.getWhitelistedPlayers().stream()
                .anyMatch(p -> "ProbeGuest".equals(p.getName())));
        tnt.setType(Material.TNT);
        tnt.getRelative(1, 0, 0).setType(Material.REDSTONE_BLOCK);
        player.setSneaking(true);
        commands();
    }

    private static void run(String line) { Bukkit.dispatchCommand(Bukkit.getConsoleSender(), line); }

    /** `/item` на мобе и печи, `/tp` в другой мир. */
    private void commands() {
        run("item replace entity " + cow.getUniqueId() + " armor.head with minecraft:iron_helmet");
        same.check("/item на мобе", Material.IRON_HELMET, cow.getEquipment().getHelmet().getType());
        Block oven = world.getBlockAt(-6, 151, -6);
        oven.setType(Material.FURNACE);
        run("item replace block -6 151 -6 container.1 with minecraft:coal 3");
        run("item replace block -6 151 -6 container.0 from entity " + cow.getUniqueId() + " armor.head");
        var slots = ((org.bukkit.block.Furnace) oven.getState()).getInventory();
        same.check("/item в печь: топливо", Material.COAL, slots.getFuel() == null ? null : slots.getFuel().getType());
        same.check("/item в печь с моба", Material.IRON_HELMET,
                slots.getSmelting() == null ? null : slots.getSmelting().getType());
        World nether = Bukkit.getWorlds().stream()
                .filter(w -> w.getEnvironment() == World.Environment.NETHER).findFirst().orElse(null);
        if (nether != null) {
            Cow far = world.spawn(player.getLocation().add(-3, 0, 3), Cow.class, c -> c.setAI(false));
            run("execute in minecraft:the_nether run tp " + far.getUniqueId() + " 8 100 8");
            same.check("/tp в другой мир", nether, far.getWorld());
            far.remove();
        }
    }

    void later() {
        saw("слежение началось", "track COW");
        saw("граница: сразу", "border INSTANT_MOVE");
        saw("граница: плавно", "border STARTED_MOVE");
        saw("граница доехала", "border done 900.0");
        saw("центр границы", "center 50.0");
        saw("белый список", "whitelist ProbeGuest ADDED");
        saw("TNT от редстоуна", "tnt REDSTONE");
        same.check("отмена держит TNT", Material.TNT, tnt.getType());
        saw("удушье в блоке", "hurt SUFFOCATION");
        player.hideEntity(plugin, cow);
        saw("скрытие", "hide COW");
        player.showEntity(plugin, cow);
        saw("показ", "show COW");
        same.check("поза приседания", Pose.SNEAKING, player.getPose());
        saw("смена позы", "pose SNEAKING");
        player.setSneaking(false);
        tnt.getRelative(1, 0, 0).setType(Material.AIR);
        tnt.setType(Material.AIR);
        cow.getLocation().getBlock().getRelative(0, 1, 0).setType(Material.AIR);
        cow.remove();
        same.check("печь горит от /item", true, world.getBlockAt(-6, 151, -6).getBlockData()
                instanceof org.bukkit.block.data.Lightable l && l.isLit());
        world.getBlockAt(-6, 151, -6).setType(Material.AIR);
        world.getWorldBorder().setSize(border);
    }

    void finish() {
        saw("слежение кончилось", "untrack COW");
        same.check("поза после приседания", Pose.STANDING, player.getPose());
        masked.remove();
        HandlerList.unregisterAll(this);
    }
}
