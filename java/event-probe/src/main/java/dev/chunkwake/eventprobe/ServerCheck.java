package dev.chunkwake.eventprobe;

import java.util.List;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.Player;
import org.bukkit.entity.Villager;
import org.bukkit.event.entity.CreatureSpawnEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MerchantRecipe;

/** Границы мира, достижения, рецепты, торговля, тики, карты и селекторы. */
final class ServerCheck {
    private final Player player;
    private final SettingsCheck.Same same;

    ServerCheck(Player player, SettingsCheck.Same same) {
        this.player = player;
        this.same = same;
    }

    void run() {
        part("граница", this::border);
        part("достижения", this::advancements);
        part("рецепты", this::recipes);
        part("торговля", this::trades);
        part("тики", this::ticks);
        part("селекторы", this::selectors);
        part("карты", this::maps);
        part("возрождение", this::respawn);
        part("появление", this::spawning);
        part("мир", this::world);
    }

    private void part(String name, Runnable code) {
        try {
            code.run();
        } catch (Throwable t) {
            same.check(name, "без исключений", t + " @ " + t.getStackTrace()[0]);
        }
    }

    private void border() {
        var border = player.getWorld().getWorldBorder();
        double was = border.getSize();
        border.setCenter(4, -6);
        border.setSize(2000);
        same.check("граница", "4.0 -6.0 2000.0",
                border.getCenter().getX() + " " + border.getCenter().getZ() + " " + border.getSize());
        same.check("внутри границы", "true false", border.isInside(new Location(player.getWorld(), 1000, 0, 0))
                + " " + border.isInside(new Location(player.getWorld(), 1010, 0, 0)));
        border.setWarningDistance(9);
        border.setDamageBuffer(3);
        same.check("поля границы", "9 3.0", border.getWarningDistance() + " " + border.getDamageBuffer());
        border.reset();
        same.check("сброс границы", true, border.getSize() > 5.0e7 && was > 0);
        var own = Bukkit.createWorldBorder();
        own.setSize(300);
        player.setWorldBorder(own);
        same.check("личная граница", 300.0, player.getWorldBorder().getSize());
        same.check("мир не задет", true, border.getSize() > 5.0e7);
        player.setWorldBorder(null);
        same.check("личная граница снята", null, player.getWorldBorder());
    }

    private void advancements() {
        var root = Bukkit.getAdvancement(NamespacedKey.minecraft("story/root"));
        same.check("достижение есть", true, root != null);
        same.check("достижения нет", null, Bukkit.getAdvancement(NamespacedKey.minecraft("story/none")));
        var smelt = Bukkit.getAdvancement(NamespacedKey.minecraft("story/smelt_iron"));
        same.check("родитель", true, smelt.getParent() != null && smelt.getRoot().equals(root));
        var progress = player.getAdvancementProgress(smelt);
        same.check("не выдано", false, progress.isDone());
        String criterion = smelt.getCriteria().iterator().next();
        same.check("критерий выдан", true, progress.awardCriteria(criterion));
        same.check("повторно нельзя", false, progress.awardCriteria(criterion));
        same.check("выдано", "true true", player.getAdvancementProgress(smelt).isDone() + " "
                + (progress.getDateAwarded(criterion) != null));
        same.check("критерий отозван", "true false", progress.revokeCriteria(criterion) + " " + progress.isDone());
        int total = 0;
        for (var it = Bukkit.advancementIterator(); it.hasNext(); it.next()) {
            total++;
        }
        same.check("достижений много", true, total > 100);
    }

    private void recipes() {
        NamespacedKey key = NamespacedKey.minecraft("oak_planks");
        player.undiscoverRecipe(key);
        same.check("рецепт не открыт", false, player.hasDiscoveredRecipe(key));
        same.check("рецепт открыт", "true false true", player.discoverRecipe(key) + " " + player.discoverRecipe(key)
                + " " + player.hasDiscoveredRecipe(key));
        same.check("список рецептов", true, player.getDiscoveredRecipes().contains(key));
        NamespacedKey own = new NamespacedKey("probe", "own_recipe");
        var shapeless = new org.bukkit.inventory.ShapelessRecipe(own, new ItemStack(Material.DIAMOND));
        shapeless.addIngredient(Material.OAK_LOG);
        shapeless.setGroup("planks");
        Bukkit.addRecipe(shapeless, true);
        same.check("рецепт плагина открыт", "false 1 true 0", player.hasDiscoveredRecipe(own) + " "
                + player.discoverRecipes(List.of(own)) + " " + player.hasDiscoveredRecipe(own) + " "
                + player.discoverRecipes(List.of(own)));
        same.check("рецепт плагина в списке", true, player.getDiscoveredRecipes().contains(own));
        ItemStack[] grid = new ItemStack[9];
        grid[0] = new ItemStack(Material.OAK_LOG);
        same.check("рецепт плагина важнее ванильного", Material.DIAMOND,
                Bukkit.craftItem(grid, player.getWorld()).getType());
        same.check("рецепт плагина закрыт", "1 false", player.undiscoverRecipes(List.of(own)) + " "
                + player.hasDiscoveredRecipe(own));
        Bukkit.removeRecipe(own);
        same.check("удалённый не открыть", 0, player.discoverRecipes(List.of(own)));
    }

    private void trades() {
        var at = player.getLocation().add(3, 0, 3);
        Villager v = player.getWorld().spawn(at, Villager.class, x -> {
            x.setAI(false);
            x.setProfession(Villager.Profession.FARMER);
            x.setVillagerLevel(2);
        });
        same.check("житель", "true 2", (v.getProfession() == Villager.Profession.FARMER) + " " + v.getVillagerLevel());
        var recipe = new MerchantRecipe(new ItemStack(Material.DIAMOND, 2), 1, 5, true, 7, 0.05f);
        recipe.addIngredient(new ItemStack(Material.DIRT, 3));
        recipe.addIngredient(new ItemStack(Material.STICK));
        v.setRecipes(List.of(recipe));
        same.check("сделок", 1, v.getRecipeCount());
        var got = v.getRecipe(0);
        same.check("сделка", "DIAMOND 2 DIRT 3 2 1/5 7 true", got.getResult().getType() + " "
                + got.getResult().getAmount() + " " + got.getIngredients().get(0).getType() + " "
                + got.getIngredients().get(0).getAmount() + " " + got.getIngredients().size() + " "
                + got.getUses() + "/" + got.getMaxUses() + " " + got.getVillagerExperience() + " "
                + got.hasExperienceReward());
        v.remove();
    }

    private void ticks() {
        var ticks = Bukkit.getServerTickManager();
        same.check("частота тиков", "20.0 false true", ticks.getTickRate() + " " + ticks.isFrozen() + " "
                + ticks.isRunningNormally());
        ticks.setTickRate(25);
        same.check("новая частота", 25f, ticks.getTickRate());
        ticks.setTickRate(20);
    }

    private void selectors() {
        same.check("@s", List.of(player), Bukkit.selectEntities(player, "@s"));
        same.check("@a", true, Bukkit.selectEntities(Bukkit.getConsoleSender(), "@a").contains(player));
        try {
            Bukkit.selectEntities(player, "@@");
            same.check("кривой селектор", "исключение", "нет");
        } catch (IllegalArgumentException e) {
            same.check("кривой селектор", true, true);
        }
    }

    private void maps() {
        var map = Bukkit.createMap(player.getWorld());
        map.setCenterX(128);
        map.setCenterZ(-64);
        same.check("карта", "128 -64 true", map.getCenterX() + " " + map.getCenterZ() + " "
                + (Bukkit.getMap(map.getId()) == map));
    }

    private void respawn() {
        var at = new Location(player.getWorld(), 8.5, 90, 8.5);
        player.setRespawnLocation(at, true);
        var got = player.getRespawnLocation(false);
        same.check("точка возрождения", "8 90 8", got == null ? null
                : got.getBlockX() + " " + got.getBlockY() + " " + got.getBlockZ());
        player.setRespawnLocation(null);
        same.check("точка снята", null, player.getRespawnLocation(false));
        org.bukkit.Location death = new org.bukkit.Location(player.getWorld(), 3, 70, -4);
        player.setLastDeathLocation(death);
        same.check("место смерти", death, player.getLastDeathLocation());
        player.setLastDeathLocation(null);
    }

    private void spawning() {
        var seen = new boolean[1];
        var at = player.getLocation().add(-3, 0, -3);
        var cow = player.getWorld().spawn(at, org.bukkit.entity.Cow.class, CreatureSpawnEvent.SpawnReason.BREEDING,
                c -> {
                    seen[0] = c.isValid();
                    c.customName(net.kyori.adventure.text.Component.text("до события"));
                });
        same.check("настройка до события", "true true BREEDING", seen[0] + " " + (cow.customName() != null) + " "
                + cow.getEntitySpawnReason());
        cow.getEquipment().clear();
        cow.remove();
        same.check("удалена", false, cow.isValid());
    }

    private void world() {
        var world = player.getWorld();
        same.check("чанк создан", "true false", world.isChunkGenerated(0, 0) + " "
                + world.isChunkGenerated(90000, 90000));
        same.check("рейдов нет", 0, world.getRaids().size());
        same.check("пустота", true, world.isVoidDamageEnabled());
    }
}
