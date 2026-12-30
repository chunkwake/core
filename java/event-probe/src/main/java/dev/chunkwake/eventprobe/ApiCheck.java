package dev.chunkwake.eventprobe;

import java.util.function.Consumer;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.Chest;
import org.bukkit.block.CreatureSpawner;
import org.bukkit.block.Skull;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Item;
import org.bukkit.entity.Player;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.PlayerInventory;
import org.bukkit.plugin.Plugin;

/**
 * Поведение API, на которое плагины полагаются молча: живые стопки слотов,
 * курсор, NBT блок-сущностей, свет после {@code setType}. Ответ сервера
 * сверяется сразу и ещё раз через секунду, когда правку применит сессия.
 */
final class ApiCheck {
    private final Plugin plugin;
    private final Consumer<String> out;
    private int bad;
    private int total;

    private ApiCheck(Plugin plugin, Consumer<String> out) {
        this.plugin = plugin;
        this.out = out;
    }

    static void run(Plugin plugin, Consumer<String> out) {
        ApiCheck check = new ApiCheck(plugin, out);
        Player player = Bukkit.getOnlinePlayers().stream().findFirst().orElse(null);
        if (player == null) {
            out.accept("BAD нет игрока");
            return;
        }
        check.step("blocks", () -> check.blocks(player.getWorld()));
        check.step("containers", () -> check.containers(player.getWorld()));
        check.step("light", () -> check.light(player.getWorld()));
        check.step("player", () -> check.player(player));
        check.step("dropped", () -> check.dropped(player));
        check.step("commands", () -> check.commands(player));
        check.step("nested", () -> check.nested(player));
        check.step("summon", () -> check.summon(player.getWorld()));
        check.step("equality", () -> check.equality(player));
        check.step("neighbours", () -> check.neighbours(player));
        check.step("recipes", () -> check.recipes(player));
        BlocksCheck blocks = new BlocksCheck(player.getWorld(), check::same);
        check.step("supports", blocks::start);
        Bukkit.getScheduler().runTaskLater(plugin, () -> check.step("supports later", blocks::later), 50);
        new ServerCheck(player, check::same).run();
        EntitiesCheck entities = new EntitiesCheck(player, check::same);
        check.step("entities", entities::start);
        Bukkit.getScheduler().runTaskLater(plugin, () -> check.step("entities later", entities::later), 45);
        SettingsCheck settings = new SettingsCheck(player, check::same);
        check.step("settings", settings::start);
        WorldMoreCheck wide = new WorldMoreCheck(plugin, player, check::same);
        Bukkit.getScheduler().runTaskLater(plugin, () -> check.step("world", wide::start), 380);
        Bukkit.getScheduler().runTaskLater(plugin, () -> check.step("world later", wide::later), 430);
        MoreEventsCheck more = new MoreEventsCheck(plugin, player, check::same);
        Bukkit.getScheduler().runTaskLater(plugin, () -> check.step("events", more::start), 460);
        Bukkit.getScheduler().runTaskLater(plugin, () -> check.step("events later", more::later), 500);
        Bukkit.getScheduler().runTaskLater(plugin, () -> {
            check.step("events finish", more::finish);
            out.accept("events done " + check.total + " bad " + check.bad);
        }, 515);
        Combat combat = check.new Combat(player);
        check.step("combat", combat::start);
        Bukkit.getScheduler().runTaskLater(plugin, () -> {
            check.step("later", () -> check.later(player));
            check.step("combat later", combat::finish);
            check.step("settings later", settings::later);
            out.accept("done " + check.total + " bad " + check.bad);
        }, 20L);
        Bukkit.getScheduler().runTaskLater(plugin, () -> new EnchantCheck(plugin, player, check::same)
                .run(name -> out.accept(name + " " + check.total + " bad " + check.bad)), 60L);
    }

    /** Рецепты плагина: все виды, точный ингредиент, снятие ванильного. */
    private void recipes(Player player) {
        var server = Bukkit.getServer();
        World world = player.getWorld();
        ItemStack named = new ItemStack(Material.PAPER);
        named.editMeta(m -> m.itemName(net.kyori.adventure.text.Component.text("Талон")));
        ItemStack prize = new ItemStack(Material.NETHER_STAR, 2);
        prize.editMeta(m -> m.setCustomModelData(77));
        var exact = new org.bukkit.inventory.RecipeChoice.ExactChoice(named);
        var shaped = new org.bukkit.inventory.ShapedRecipe(new org.bukkit.NamespacedKey(plugin, "shaped"), prize)
                .shape("p ", "ds").setIngredient('p', exact)
                .setIngredient('d', Material.DIRT).setIngredient('s', Material.STONE);
        same("рецепт добавлен", true, server.addRecipe(shaped));
        ItemStack[] grid = new ItemStack[9];
        grid[4] = named.clone();
        grid[7] = new ItemStack(Material.DIRT, 3);
        grid[8] = new ItemStack(Material.STONE);
        var made = server.craftItemResult(grid, world);
        same("крафт по точному ингредиенту", prize, made.getResult());
        same("сетка после крафта", 2, made.getResultingMatrix()[7].getAmount());
        same("рецепт сетки", shaped.getKey(),
                ((org.bukkit.Keyed) server.getCraftingRecipe(grid, world)).getKey());
        grid[4] = new ItemStack(Material.PAPER);
        same("обычная бумага не подходит", true, server.craftItemResult(grid, world).getResult().isEmpty());
        var back = (org.bukkit.inventory.ShapedRecipe) server.getRecipe(shaped.getKey());
        same("форма рецепта", "2x2", back.getShape()[0].length() + "x" + back.getShape().length);
        boolean thrown = false;
        try {
            server.addRecipe(shaped);
        } catch (IllegalStateException e) {
            thrown = true;
        }
        same("повторный ключ — исключение", true, thrown);

        same("печь", true, server.addRecipe(new org.bukkit.inventory.FurnaceRecipe(
                new org.bukkit.NamespacedKey(plugin, "smelt"), new ItemStack(Material.EMERALD),
                Material.BRICK, 5f, 20)));
        same("камнерез", true, server.addRecipe(new org.bukkit.inventory.StonecuttingRecipe(
                new org.bukkit.NamespacedKey(plugin, "cut"), new ItemStack(Material.CLAY, 4), Material.BRICK)));
        same("кузница", true, server.addRecipe(new org.bukkit.inventory.SmithingTransformRecipe(
                new org.bukkit.NamespacedKey(plugin, "smith"), new ItemStack(Material.MACE),
                new org.bukkit.inventory.RecipeChoice.MaterialChoice(Material.BRICK),
                new org.bukkit.inventory.RecipeChoice.MaterialChoice(Material.STICK),
                new org.bukkit.inventory.RecipeChoice.MaterialChoice(Material.STRING))));
        smelted = world.getBlockAt(player.getLocation().getBlockX() + 4, 90, player.getLocation().getBlockZ());
        smelted.setType(Material.FURNACE);
        var furnace = ((org.bukkit.block.Furnace) smelted.getState()).getInventory();
        furnace.setFuel(new ItemStack(Material.COAL));
        furnace.setSmelting(new ItemStack(Material.BRICK, 2));

        var stick = org.bukkit.NamespacedKey.minecraft("stick");
        same("ванильный рецепт", Material.STICK, server.getRecipe(stick).getResult().getType());
        same("рецепты на палку", true, server.getRecipesFor(new ItemStack(Material.STICK)).size() >= 1);
        java.util.Set<String> kinds = new java.util.TreeSet<>();
        int count = 0;
        for (var it = server.recipeIterator(); it.hasNext(); count++) {
            kinds.add(it.next().getClass().getSimpleName());
        }
        same("всего рецептов больше 1300 (" + count + ")", true, count > 1300);
        same("видов рецептов", "[BlastingRecipe, CampfireRecipe, Complex, FurnaceRecipe, ShapedRecipe, "
                + "ShapelessRecipe, SmithingTransformRecipe, SmithingTrimRecipe, SmokingRecipe, "
                + "StonecuttingRecipe]", kinds.toString());
        ItemStack[] planks = new ItemStack[9];
        planks[0] = planks[3] = new ItemStack(Material.OAK_PLANKS);
        same("палки", 4, server.craftItemResult(planks, world).getResult().getAmount());
        same("снят ванильный", true, server.removeRecipe(stick));
        same("палок больше нет", true, server.craftItemResult(planks, world).getResult().isEmpty()
                || server.craftItemResult(planks, world).getResult().getType() != Material.STICK);
        same("нет в списке", false, server.hasRecipe(stick));
        server.removeRecipe(shaped.getKey());
        same("снят свой", null, server.getRecipe(shaped.getKey()));
    }

    private Block smelted;

    private void step(String name, Runnable body) {
        try {
            body.run();
        } catch (Throwable t) {
            same(name, "без исключений", t + " @ " + t.getStackTrace()[0]);
        }
    }

    private void same(String what, Object want, Object got) {
        total++;
        if (java.util.Objects.equals(want, got)) {
            out.accept("ok " + what);
        } else {
            bad++;
            out.accept("BAD " + what + ": ждали " + want + ", получили " + got);
        }
    }

    private static int amount(ItemStack s) {
        return s == null ? 0 : s.getAmount();
    }

    private void player(Player player) {
        PlayerInventory inv = player.getInventory();
        inv.clear();
        inv.setHeldItemSlot(0);
        inv.setItem(0, new ItemStack(Material.STONE, 10));
        ItemStack hand = inv.getItemInMainHand();
        hand.setAmount(7);
        same("рука: setAmount меняет слот", 7, amount(inv.getItem(0)));
        hand.setAmount(6);
        same("рука: ссылка живёт после своей правки", 6, amount(inv.getItem(0)));

        ItemStack taken = inv.getItem(0);
        inv.setItem(0, null);
        taken.setAmount(64);
        same("старая ссылка не дублирует предмет", 0, amount(inv.getItem(0)));

        inv.setItem(1, new ItemStack(Material.DIAMOND_SWORD));
        ItemStack sword = inv.getItem(1);
        var meta = sword.getItemMeta();
        meta.setDisplayName("Клинок");
        sword.setItemMeta(meta);
        same("setItemMeta меняет слот", "Клинок", inv.getItem(1).getItemMeta().getDisplayName());

        ItemStack mine = new ItemStack(Material.DIRT, 5);
        inv.setItem(2, mine);
        mine.setAmount(50);
        same("setItem кладёт копию", 5, amount(inv.getItem(2)));
        inv.getItem(2).clone().setAmount(1);
        same("clone не связан со слотом", 5, amount(inv.getItem(2)));
        inv.getItem(2).setAmount(0);
        same("setAmount(0) очищает слот", null, inv.getItem(2));

        player.setItemOnCursor(new ItemStack(Material.EMERALD, 3));
        same("курсор: предмет", Material.EMERALD, player.getItemOnCursor().getType());
        player.getItemOnCursor().setAmount(2);
        same("курсор: зеркало", 2, player.getItemOnCursor().getAmount());
    }

    /** Ванильные команды из плагинов: награды, крейты, квесты. */
    private void commands(Player player) {
        player.getInventory().setItem(8, null);
        same("консоль: give", true, Bukkit.dispatchCommand(Bukkit.getConsoleSender(),
                "give " + player.getName() + " minecraft:diamond 3"));
        same("консоль: minecraft:time", true, Bukkit.dispatchCommand(Bukkit.getConsoleSender(),
                "minecraft:time set 6000"));
        same("консоль: время", 6000L, player.getWorld().getTime() / 100 * 100);
        same("неизвестная команда", false, Bukkit.dispatchCommand(Bukkit.getConsoleSender(), "nosuchcommand"));
        same("игрок: performCommand", true, player.performCommand("effect give @s minecraft:speed 30"));
        java.util.List<String> heard = new java.util.ArrayList<>();
        var sender = Bukkit.createCommandSender(m -> heard.add(
                net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer.plainText().serialize(m)));
        Bukkit.dispatchCommand(sender, "seed");
        same("свой отправитель слышит ответ", 1, heard.size());
    }

    /** Событие, вызванное самим плагином, приходит до возврата и отменяется. */
    private void nested(Player player) {
        World world = player.getWorld();
        boolean[] seen = new boolean[1];
        var listener = new org.bukkit.event.Listener() { };
        Bukkit.getPluginManager().registerEvent(org.bukkit.event.entity.CreatureSpawnEvent.class, listener,
                org.bukkit.event.EventPriority.NORMAL, (l, e) -> {
                    seen[0] = true;
                    ((org.bukkit.event.Cancellable) e).setCancelled(true);
                }, plugin);
        try {
            int before = world.getEntitiesByClass(org.bukkit.entity.Cow.class).size();
            Bukkit.dispatchCommand(Bukkit.getConsoleSender(), "summon minecraft:cow 4 -50 4");
            same("вложенное событие пришло сразу", true, seen[0]);
            same("вложенное событие отменяется", before,
                    world.getEntitiesByClass(org.bukkit.entity.Cow.class).size());
        } finally {
            org.bukkit.event.HandlerList.unregisterAll(listener);
        }
    }

    /** Соседи по точным границам ящика, счётчики мира равны длинам списков. */
    private void neighbours(Player player) {
        World world = player.getWorld();
        Location at = new Location(world, 6.5, -40, 6.5);
        var pig = world.spawn(at, org.bukkit.entity.Pig.class, p -> p.setAI(false));
        var stand = world.spawn(at, org.bukkit.entity.ArmorStand.class, s -> s.setGravity(false));
        try {
            // Свинья 0,9×0,9, стойка 0,5×1,975: ящик справа от точки.
            same("соседи: задет край свиньи", java.util.Set.of(pig), beside(at, 0.40));
            same("соседи: мимо обоих", java.util.Set.of(), beside(at, 0.46));
            same("соседи: задеты оба", java.util.Set.of(pig, stand), beside(at, 0.20));
            same("соседи по типу", java.util.List.of(pig),
                    java.util.List.copyOf(world.getNearbyEntitiesByType(org.bukkit.entity.Pig.class, at, 1)));
            same("число сущностей", world.getEntities().size(), world.getEntityCount());
            same("число чанков", world.getLoadedChunks().length, world.getChunkCount());
            // 20 * 1.07 в double чуть больше 21.4: Paper сравнивает float.
            pig.getAttribute(org.bukkit.attribute.Attribute.MAX_HEALTH).setBaseValue(20 * 1.07);
            pig.setHealth(20 * 1.07);
            same("здоровье до дробного максимума", pig.getMaxHealth(), pig.getHealth());
            // Тикет сам догружает чанк, `/place` в незагруженный ничего не пишет.
            var owner = plugin;
            same("чанк до тикета", false, world.isChunkLoaded(90, 90));
            world.addPluginChunkTicket(90, 90, owner);
            same("чанк с тикетом", true, world.isChunkLoaded(90, 90));
            world.removePluginChunkTicket(90, 90, owner);
            int tiles = world.getTileEntityCount();
            var block = world.getBlockAt(6, -38, 6);
            block.setType(org.bukkit.Material.CHEST, false);
            same("число блок-сущностей", tiles + 1, world.getTileEntityCount());
            block.setType(org.bukkit.Material.AIR, false);
            same("блок-сущность убрана", tiles, world.getTileEntityCount());
        } finally {
            pig.remove();
            stand.remove();
        }
    }

    private static java.util.Set<org.bukkit.entity.Entity> beside(Location at, double from) {
        var box = new org.bukkit.util.BoundingBox(at.getX() + from, at.getY(), at.getZ() - 0.1,
                at.getX() + from + 1, at.getY() + 0.5, at.getZ() + 0.1);
        return new java.util.HashSet<>(at.getWorld().getNearbyEntities(box));
    }

    /** Обёртки одного объекта равны и годятся ключами {@code HashMap}. */
    private void equality(Player player) {
        World world = player.getWorld();
        Location at = player.getLocation();
        pair("блок", world.getBlockAt(at), world.getBlockAt(at));
        pair("снимок блока", world.getBlockAt(at).getState(), world.getBlockAt(at).getState());
        same("равенство: разные блоки", false,
                world.getBlockAt(at).equals(world.getBlockAt(at.clone().add(1, 0, 0))));
        pair("чанк", world.getChunkAt(0, 0), world.getChunkAt(0, 0));
        same("равенство: разные чанки", false, world.getChunkAt(0, 0).equals(world.getChunkAt(0, 1)));
        pair("игрок и OfflinePlayer", player, Bukkit.getOfflinePlayer(player.getUniqueId()));
        pair("OfflinePlayer и игрок", Bukkit.getOfflinePlayer(player.getUniqueId()), player);
        Entity cow = world.spawnEntity(at, EntityType.COW);
        pair("моб", cow, Bukkit.getEntity(cow.getUniqueId()));
        cow.remove();
        Entity stand = world.spawnEntity(at, EntityType.ARMOR_STAND);
        pair("стойка", stand, Bukkit.getEntity(stand.getUniqueId()));
        stand.remove();
    }

    private void pair(String what, Object a, Object b) {
        same("равенство: " + what, true, a.equals(b) && a.hashCode() == b.hashCode());
    }

    /** {@code /summon} создаёт все виды, а мир и селекторы их видят. */
    private void summon(World world) {
        for (String kind : new String[] {"snowball", "egg", "splash_potion", "experience_bottle", "small_fireball",
                "fireball", "wind_charge", "firework_rocket", "arrow", "armor_stand", "text_display", "item_display"}) {
            command("summon minecraft:" + kind + " 40 150 40 {Tags:[\"probe\"]}");
            EntityType type = EntityType.fromName(kind);
            long seen = world.getEntities().stream().filter(e -> e.getType() == type
                    && e.getScoreboardTags().contains("probe")).count();
            same("summon " + kind, 1L, seen);
            command("kill @e[tag=probe]");
            same("kill " + kind, false, world.getEntities().stream().anyMatch(e -> e.getType() == type
                    && e.getLocation().getY() > 140));
        }
    }

    /**
     * Урон, снаряды и смерть: кто ударил, чем, отмена и правка величины.
     * Удары приходят событиями на следующих тиках, поэтому итог — в {@code finish}.
     */
    private final class Combat implements org.bukkit.event.Listener {
        private final Player player;
        private final World world;
        private final java.util.Map<String, String> seen = new java.util.concurrent.ConcurrentHashMap<>();
        private final org.bukkit.NamespacedKey tag = new org.bukkit.NamespacedKey(plugin, "shot");
        private org.bukkit.entity.Zombie byPlayer;
        private org.bukkit.entity.Cow spared;
        private org.bukkit.entity.Cow softened;
        private org.bukkit.entity.Pig doomed;
        private org.bukkit.entity.Pig revived;
        private org.bukkit.entity.Sheep shot;

        Combat(Player player) {
            this.player = player;
            this.world = player.getWorld();
        }

        private <T extends org.bukkit.entity.LivingEntity> T mob(Class<T> type, int x) {
            Location at = player.getLocation().add(x, 0, 12);
            at.getBlock().getRelative(org.bukkit.block.BlockFace.DOWN).setType(Material.STONE, false);
            T mob = world.spawn(at, type);
            mob.setAI(false);
            return mob;
        }

        void start() {
            Bukkit.getPluginManager().registerEvents(this, plugin);
            byPlayer = mob(org.bukkit.entity.Zombie.class, 0);
            spared = mob(org.bukkit.entity.Cow.class, 3);
            softened = mob(org.bukkit.entity.Cow.class, 6);
            doomed = mob(org.bukkit.entity.Pig.class, 9);
            revived = mob(org.bukkit.entity.Pig.class, 12);
            shot = mob(org.bukkit.entity.Sheep.class, 15);
            byPlayer.damage(3, player);
            spared.damage(4);
            softened.damage(6);
            doomed.damage(1000, player);
            revived.damage(1000);
            Location from = shot.getLocation().add(0, 0.6, -3);
            var arrow = world.spawnArrow(from, new org.bukkit.util.Vector(0, 0, 1), 1.5f, 0f);
            arrow.setShooter(player);
            arrow.setMetadata("probe", new org.bukkit.metadata.FixedMetadataValue(plugin, 7));
            arrow.getPersistentDataContainer().set(tag, org.bukkit.persistence.PersistentDataType.INTEGER, 9);
            player.launchProjectile(org.bukkit.entity.Snowball.class, new org.bukkit.util.Vector(0, 2, 0));
        }

        @org.bukkit.event.EventHandler
        public void on(org.bukkit.event.entity.EntityDamageEvent e) {
            var id = e.getEntity().getUniqueId();
            if (id.equals(byPlayer.getUniqueId())) {
                seen.putIfAbsent("игрок бьёт", e.getCause() + " " + (e instanceof org.bukkit.event.entity.EntityDamageByEntityEvent by
                        ? by.getDamager().getName() : "-") + " " + e.getDamage());
            } else if (id.equals(spared.getUniqueId())) {
                e.setCancelled(true);
            } else if (id.equals(softened.getUniqueId())) {
                e.setDamage(2);
            } else if (id.equals(shot.getUniqueId())
                    && e instanceof org.bukkit.event.entity.EntityDamageByEntityEvent by) {
                var d = by.getDamager();
                seen.put("стрела", e.getCause() + " " + d.getType() + " "
                        + (d instanceof org.bukkit.entity.Projectile p && p.getShooter() instanceof Player s ? s.getName() : "-")
                        + " " + (d.hasMetadata("probe") ? d.getMetadata("probe").get(0).asInt() : 0)
                        + " " + d.getPersistentDataContainer().get(tag, org.bukkit.persistence.PersistentDataType.INTEGER));
            }
        }

        @org.bukkit.event.EventHandler
        public void on(org.bukkit.event.entity.ProjectileLaunchEvent e) {
            if (e.getEntity() instanceof org.bukkit.entity.Snowball ball) {
                seen.put("бросок", ball.getShooter() instanceof Player p ? p.getName() : String.valueOf(ball.getShooter()));
                seen.put("бросок: скорость", String.valueOf(ball.getVelocity().getY() > 1));
            }
        }

        @org.bukkit.event.EventHandler
        public void on(org.bukkit.event.entity.ProjectileHitEvent e) {
            if (e.getHitEntity() != null && e.getHitEntity().getUniqueId().equals(shot.getUniqueId())) {
                seen.put("попадание", e.getEntity().getType() + " "
                        + (e.getEntity().hasMetadata("probe") ? 7 : 0));
            }
        }

        @org.bukkit.event.EventHandler
        public void on(org.bukkit.event.entity.EntityDeathEvent e) {
            if (e.getEntity().getUniqueId().equals(revived.getUniqueId())) {
                e.setReviveHealth(5);
                e.setCancelled(true);
            } else if (e.getEntity().getUniqueId().equals(doomed.getUniqueId())) {
                var by = e.getDamageSource().getCausingEntity();
                seen.put("смерть", by == null ? "-" : by.getName());
                e.getDrops().clear();
                e.getDrops().add(new ItemStack(Material.EMERALD, 3));
            }
        }

        void finish() {
            org.bukkit.event.HandlerList.unregisterAll(this);
            String me = player.getName();
            same("урон: игрок ударил моба", "ENTITY_ATTACK " + me + " 3.0", seen.get("игрок бьёт"));
            same("урон: getLastDamageCause", true, byPlayer.getLastDamageCause() != null);
            same("урон: отменён", 10.0, spared.getHealth());
            same("урон: setDamage", 8.0, softened.getHealth());
            same("урон: стрела с владельцем и метками", "PROJECTILE ARROW " + me + " 7 9", seen.get("стрела"));
            same("снаряд: попадание с меткой", "ARROW 7", seen.get("попадание"));
            same("снаряд: бросок игрока", me, seen.get("бросок"));
            same("снаряд: скорость в событии", "true", seen.get("бросок: скорость"));
            same("смерть: виновник", me, seen.get("смерть"));
            same("смерть: добыча сразу", true, world.getEntitiesByClass(Item.class).stream()
                    .anyMatch(i -> i.getItemStack().getType() == Material.EMERALD && i.getItemStack().getAmount() == 3));
            same("смерть: отменена", 5.0, revived.isDead() ? -1.0 : revived.getHealth());
            for (var e : new org.bukkit.entity.Entity[] {byPlayer, spared, softened, revived, shot}) {
                e.remove();
            }
        }
    }

    /** Через секунду сессия уже применила команды и переписала снимок. */
    private void later(Player player) {
        var oven = ((org.bukkit.block.Furnace) smelted.getState()).getInventory();
        same("печь сплавила по рецепту плагина", new ItemStack(Material.EMERALD), oven.getResult());
        smelted.setType(Material.AIR);
        PlayerInventory inv = player.getInventory();
        same("сессия: камень не вернулся", false, inv.contains(Material.STONE));
        same("сессия: имя меча", "Клинок", inv.getItem(1) == null || !inv.getItem(1).hasItemMeta() ? null
                : inv.getItem(1).getItemMeta().getDisplayName());
        same("сессия: слот 2 пуст", null, inv.getItem(2));
        same("сессия: выданы алмазы", true, inv.contains(Material.DIAMOND, 3));
        same("сессия: эффект", true, player.hasPotionEffect(org.bukkit.potion.PotionEffectType.SPEED));
        same("сессия: курсор", 2, player.getItemOnCursor().getAmount());
        player.setItemOnCursor(null);
        same("курсор очищен", Material.AIR, player.getItemOnCursor().getType());
    }

    private void dropped(Player player) {
        Item item = player.getWorld().dropItem(player.getLocation().add(3, 5, 3), new ItemStack(Material.APPLE, 9));
        item.setPickupDelay(1000);
        item.getItemStack().setAmount(4);
        same("лежащий предмет: зеркало", 4, amount(item.getItemStack()));
        same("лежащий предмет: задержка", 1000, item.getPickupDelay());
        item.setVelocity(new org.bukkit.util.Vector(0, 0.5, 0));
        same("лежащий предмет: скорость", 0.5, item.getVelocity().getY());
        item.addScoreboardTag("probe");
        same("лежащий предмет: метка", true, item.getScoreboardTags().contains("probe"));
        same("лежащий предмет: виден миру", true, player.getWorld().getEntities().contains(item));
        same("лежащий предмет: getEntity", item, Bukkit.getEntity(item.getUniqueId()));
        item.remove();
        same("лежащий предмет: убран", false, item.isValid());
        Snowballs.check(this, player);
    }

    /** {@code launchProjectile} всех видов: стрелок, скорость и настройка до запуска. */
    private static final class Snowballs {
        @SuppressWarnings("unchecked")
        static void check(ApiCheck check, Player player) {
            for (Class<?> type : new Class<?>[] {org.bukkit.entity.Snowball.class, org.bukkit.entity.Arrow.class,
                    org.bukkit.entity.Trident.class, org.bukkit.entity.SmallFireball.class,
                    org.bukkit.entity.WindCharge.class, org.bukkit.entity.Firework.class,
                    org.bukkit.entity.SplashPotion.class}) {
                var shot = player.launchProjectile((Class<? extends org.bukkit.entity.Projectile>) type,
                        new org.bukkit.util.Vector(0, 1, 0), p -> p.addScoreboardTag("mine"));
                check.same("launch " + type.getSimpleName(), "true true true 1.0", type.isInstance(shot) + " "
                        + player.equals(shot.getShooter()) + " " + shot.getScoreboardTags().contains("mine")
                        + " " + shot.getVelocity().getY());
                shot.remove();
            }
        }
    }

    private void containers(World world) {
        Inventory menu = Bukkit.createInventory(null, 9, "menu");
        menu.setItem(4, new ItemStack(Material.PAPER, 8));
        menu.getItem(4).setAmount(3);
        same("меню: зеркало", 3, amount(menu.getItem(4)));
        same("меню: getContents — зеркала", 1, set(menu.getContents()[4], menu, 4));

        Block block = world.getBlockAt(5, -40, 5);
        block.setType(Material.CHEST, false);
        Inventory chest = ((Chest) block.getState()).getInventory();
        chest.setItem(13, new ItemStack(Material.GOLD_INGOT, 20));
        chest.getItem(13).setAmount(11);
        same("сундук: зеркало", 11, amount(((Chest) block.getState()).getInventory().getItem(13)));
        ItemStack stale = chest.getItem(13);
        ((Chest) block.getState()).getInventory().setItem(13, new ItemStack(Material.DIRT));
        stale.setAmount(64);
        same("сундук: чужая запись отвязывает", Material.DIRT, chest.getItem(13).getType());
        block.setType(Material.AIR, false);
    }

    private static int set(ItemStack stack, Inventory inv, int slot) {
        stack.setAmount(1);
        return amount(inv.getItem(slot));
    }

    private void blocks(World world) {
        Block block = world.getBlockAt(6, -40, 6);
        block.setType(Material.SPAWNER, false);
        CreatureSpawner spawner = (CreatureSpawner) block.getState();
        spawner.setSpawnedType(EntityType.CREEPER);
        spawner.update(true, false);
        same("спавнер хранит вид", EntityType.CREEPER, ((CreatureSpawner) block.getState()).getSpawnedType());

        block.setType(Material.PLAYER_HEAD, false);
        Skull skull = (Skull) block.getState();
        skull.setNoteBlockSound(org.bukkit.NamespacedKey.minecraft("entity.cat.ambient"));
        skull.update(true, false);
        same("голова хранит данные", "minecraft:entity.cat.ambient",
                String.valueOf(((Skull) block.getState()).getNoteBlockSound()));

        command("setblock 6 -40 6 minecraft:chest[facing=west]{Items:[{Slot:3b,id:\"minecraft:stick\",count:5}]}");
        same("setblock: блок", Material.CHEST, block.getType());
        if (block.getState() instanceof Chest chest) {
            same("setblock: NBT", 5, amount(chest.getInventory().getItem(3)));
        }
        command("fill 6 -40 6 7 -40 6 minecraft:barrel{Items:[{Slot:0b,id:\"minecraft:clay\",count:2}]}");
        for (int x = 6; x < 8; x++) {
            same("fill: NBT " + x, 2, world.getBlockAt(x, -40, 6).getState() instanceof org.bukkit.block.Barrel barrel
                    ? amount(barrel.getInventory().getItem(0)) : -1);
            world.getBlockAt(x, -40, 6).setType(Material.AIR, false);
        }
    }

    private static void command(String line) {
        Bukkit.dispatchCommand(Bukkit.getConsoleSender(), line);
    }

    /** Свет считается пачкой: чтение сразу после правки обязано его дождаться. */
    private void light(World world) {
        Location at = new Location(world, 9, -30, 9);
        Block lamp = at.getBlock();
        lamp.setType(Material.GLOWSTONE, false);
        same("свет: источник", 15, (int) lamp.getLightFromBlocks());
        same("свет: в пяти блоках", 10, (int) lamp.getRelative(5, 0, 0).getLightFromBlocks());
        same("свет: за границей чанка", 5, (int) lamp.getRelative(10, 0, 0).getLightFromBlocks());
        lamp.setType(Material.AIR, false);
        same("свет: погас", 0, (int) lamp.getRelative(5, 0, 0).getLightFromBlocks());
        for (int x = -2; x <= 2; x++) {
            for (int z = -2; z <= 2; z++) {
                lamp.getRelative(x, 3, z).setType(Material.STONE, false);
            }
        }
        same("небо: под навесом", 12, (int) lamp.getRelative(0, 2, 0).getLightFromSky());
        for (int x = -2; x <= 2; x++) {
            for (int z = -2; z <= 2; z++) {
                lamp.getRelative(x, 3, z).setType(Material.AIR, false);
            }
        }
        same("небо: навес убран", 15, (int) lamp.getRelative(0, 2, 0).getLightFromSky());
    }
}
