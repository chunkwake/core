package dev.chunkwake.eventprobe;

import java.util.List;
import java.util.Random;
import net.kyori.adventure.bossbar.BossBar;
import net.kyori.adventure.text.Component;
import org.bukkit.Bukkit;
import org.bukkit.Fluid;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.TreeType;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.conversations.Conversation;
import org.bukkit.conversations.ConversationContext;
import org.bukkit.conversations.ConversationFactory;
import org.bukkit.conversations.Prompt;
import org.bukkit.conversations.StringPrompt;
import org.bukkit.entity.Cow;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.ExperienceOrb;
import org.bukkit.entity.Player;
import org.bukkit.entity.minecart.RideableMinecart;
import org.bukkit.event.EventHandler;
import org.bukkit.event.HandlerList;
import org.bukkit.event.Listener;
import org.bukkit.event.block.BrewingStartEvent;
import org.bukkit.event.vehicle.VehicleBlockCollisionEvent;
import org.bukkit.event.vehicle.VehicleEntityCollisionEvent;
import org.bukkit.inventory.ItemStack;
import org.bukkit.loot.LootContext;
import org.bukkit.plugin.Plugin;
import org.bukkit.util.Vector;

/** Деревья, жидкости, лучи, чары, добыча, настройки сервера, полосы и толкотня. */
final class WorldMoreCheck implements Listener {
    private final Plugin plugin;
    private final Player player;
    private final World world;
    private final SettingsCheck.Same same;
    private Cow left;
    private Cow right;
    private Block sapling;
    private final java.util.Set<String> seen = new java.util.HashSet<>();
    private final List<org.bukkit.entity.Entity> spare = new java.util.ArrayList<>();
    private Block stand;
    private Cow walker;
    private int ticks;
    private Block wall;

    WorldMoreCheck(Plugin plugin, Player player, SettingsCheck.Same same) {
        this.plugin = plugin;
        this.player = player;
        this.world = player.getWorld();
        this.same = same;
    }

    void start() {
        part("деревья", this::trees);
        part("жидкости", this::fluids);
        part("ломка", this::breaking);
        part("лучи", this::rays);
        part("чары", this::enchanting);
        part("добыча", this::loot);
        part("сервер", this::server);
        part("полосы", this::bars);
        part("разговор", this::talk);
        part("снимок", this::snapshot);
        part("толкотня", this::crowd);
        part("лимиты спавна", this::limits);
        part("плагин на ходу", this::load);
        part("цели мобов", this::goals);
        Bukkit.getPluginManager().registerEvents(this, plugin);
        part("события мира", this::causes);
    }

    private interface Step {
        void run() throws Exception;
    }

    private void part(String name, Step code) {
        try {
            code.run();
        } catch (Throwable t) {
            same.check(name, "без исключений", t + " @ " + t.getStackTrace()[0]);
        }
    }

    private void clear(int x, int y, int z, int r) {
        for (int dx = -r; dx <= r; dx++) {
            for (int dz = -r; dz <= r; dz++) {
                for (int dy = 0; dy <= 14; dy++) {
                    world.getBlockAt(x + dx, y + dy, z + dz).setType(Material.AIR, false);
                }
            }
        }
    }

    private void trees() {
        Block soil = world.getBlockAt(-20, -20, -20);
        soil.setType(Material.DIRT, false);
        Block trunk = soil.getRelative(0, 1, 0);
        same.check("берёза выросла", true, world.generateTree(trunk.getLocation(), TreeType.BIRCH));
        same.check("ствол берёзы", Material.BIRCH_LOG, trunk.getType());
        clear(-20, -20, -20, 5);
        soil.setType(Material.DIRT, false);
        int[] seen = new int[1];
        same.check("дерево с отбором", true, world.generateTree(trunk.getLocation(), new Random(5), TreeType.TREE,
                (java.util.function.Predicate<? super org.bukkit.block.BlockState>) state -> {
                    seen[0]++;
                    return !org.bukkit.Tag.LEAVES.isTagged(state.getType());
                }));
        same.check("отбор видел блоки", true, seen[0] > 10);
        boolean leaves = false;
        for (int y = 0; y < 12; y++) {
            for (int x = -4; x <= 4; x++) {
                for (int z = -4; z <= 4; z++) {
                    leaves |= org.bukkit.Tag.LEAVES.isTagged(trunk.getRelative(x, y, z).getType());
                }
            }
        }
        same.check("листву плагин не пустил", "false OAK_LOG", leaves + " " + trunk.getType());
        clear(-20, -20, -20, 5);
    }

    private void fluids() {
        Block b = world.getBlockAt(-20, -20, -20);
        b.setType(Material.WATER, false);
        var water = world.getFluidData(b.getLocation());
        same.check("вода-источник", "WATER true 8", water.getFluidType().getKey().getKey().toUpperCase() + " "
                + water.isSource() + " " + water.getLevel());
        b.setBlockData(Bukkit.createBlockData("minecraft:lava[level=3]"), false);
        var lava = world.getFluidData(b.getLocation());
        same.check("текущая лава", true, lava.getFluidType() == Fluid.FLOWING_LAVA && lava.getLevel() == 5);
        b.setBlockData(Bukkit.createBlockData("minecraft:oak_slab[waterlogged=true]"), false);
        same.check("вода в плите", true, world.getFluidData(b.getLocation()).getFluidType() == Fluid.WATER);
        b.setType(Material.AIR, false);
        same.check("жидкости нет", true, world.getFluidData(b.getLocation()).getFluidType() == Fluid.EMPTY);
    }

    private void breaking() {
        Block b = world.getBlockAt(-20, -20, -20);
        b.setType(Material.DIRT, false);
        same.check("ломка с осколками", "true AIR", b.breakNaturally(true) + " " + b.getType());
        same.check("воздух не ломается", false, b.breakNaturally(true, true));
        for (var item : world.getNearbyEntitiesByType(org.bukkit.entity.Item.class, b.getLocation(), 4)) {
            item.remove();
        }
        same.check("факел в воздухе", false, b.canPlace(Material.TORCH.createBlockData()));
        same.check("камень в воздухе", true, b.canPlace(Material.STONE.createBlockData()));
        b.setType(Material.OBSIDIAN, false);
        float slow = b.getBreakSpeed(player);
        b.setType(Material.DIRT, false);
        float fast = b.getBreakSpeed(player);
        same.check("скорость ломки", true, slow > 0 && fast > slow);
        b.setType(Material.AIR, false);
        Block soil = world.getBlockAt(-20, -20, -14);
        soil.setType(Material.GRASS_BLOCK, false);
        sapling = soil.getRelative(0, 1, 0);
        sapling.setType(Material.OAK_SAPLING, false);
        for (int i = 0; i < 400 && sapling.getType() == Material.OAK_SAPLING; i++) {
            sapling.randomTick();
        }
        same.check("саженец растёт по тикам", Material.OAK_LOG, sapling.getType());
        clear(-20, -20, -14, 5);
    }

    private void rays() {
        Block b = world.getBlockAt(-20, -20, -20);
        b.setType(Material.STONE, false);
        Location from = new Location(world, -25.5, -19.5, -19.5);
        var hit = world.rayTrace(r -> r.start(from).direction(new Vector(1, 0, 0)).maxDistance(10)
                .targets(io.papermc.paper.raytracing.RayTraceTarget.BLOCK));
        same.check("луч настройкой", b, hit == null ? null : hit.getHitBlock());
        boolean refused = false;
        try {
            world.rayTrace(r -> r.start(from));
        } catch (IllegalStateException e) {
            refused = true;
        }
        same.check("луч без цели", true, refused);
        b.setType(Material.AIR, false);
        same.check("кадр чанка заново", true, world.refreshChunk(0, 0));
    }

    private void enchanting() {
        var factory = Bukkit.getItemFactory();
        ItemStack sword = factory.enchantWithLevels(new ItemStack(Material.DIAMOND_SWORD), 30, false, new Random(1));
        same.check("меч зачарован", true, !sword.getEnchantments().isEmpty());
        ItemStack book = factory.enchantWithLevels(new ItemStack(Material.BOOK), 30, true, new Random(1));
        same.check("книга зачарована", true, book.getType() == Material.ENCHANTED_BOOK
                && ((org.bukkit.inventory.meta.EnchantmentStorageMeta) book.getItemMeta()).hasStoredEnchants());
    }

    private void loot() {
        var table = Bukkit.getLootTable(NamespacedKey.minecraft("chests/simple_dungeon"));
        same.check("таблица найдена", true, table != null);
        same.check("чужой таблицы нет", null, Bukkit.getLootTable(new NamespacedKey("nope", "nope")));
        var context = new LootContext.Builder(player.getLocation()).build();
        same.check("добыча не пуста", true, !table.populateLoot(new Random(3), context).isEmpty());
        var inventory = Bukkit.createInventory(null, 27);
        table.fillInventory(inventory, new Random(3), context);
        same.check("сундук заполнен", true, !inventory.isEmpty());
    }

    private void server() {
        var server = Bukkit.getServer();
        int max = server.getMaxPlayers();
        server.setMaxPlayers(77);
        same.check("предел игроков", 77, server.getMaxPlayers());
        server.setMaxPlayers(max);
        Component motd = server.motd();
        server.motd(Component.text("Проверка"));
        same.check("приветствие", "Проверка", server.getMotd());
        server.motd(motd);
        var mode = server.getDefaultGameMode();
        server.setDefaultGameMode(org.bukkit.GameMode.ADVENTURE);
        same.check("режим по умолчанию", org.bukkit.GameMode.ADVENTURE, server.getDefaultGameMode());
        server.setDefaultGameMode(mode);
        var perms = List.of(new org.bukkit.permissions.Permission("probe.a"),
                new org.bukkit.permissions.Permission("probe.b"));
        server.getPluginManager().addPermissions(perms);
        same.check("права списком", true, server.getPluginManager().getPermission("probe.b") != null);
        perms.forEach(server.getPluginManager()::removePermission);
        same.check("шанс выпадения у игрока", 1.0F, player.getEquipment().getHelmetDropChance());
    }

    private void bars() {
        BossBar bar = BossBar.bossBar(Component.text("Полоса"), 0.5F, BossBar.Color.RED, BossBar.Overlay.PROGRESS);
        player.showBossBar(bar);
        List<BossBar> shown = new java.util.ArrayList<>();
        player.activeBossBars().forEach(shown::add);
        same.check("полоса видна", true, shown.contains(bar));
        bar.progress(0.75F);
        player.hideBossBar(bar);
        shown.clear();
        player.activeBossBars().forEach(shown::add);
        same.check("полоса убрана", false, shown.contains(bar));
        var old = Bukkit.createBossBar("Старая", org.bukkit.boss.BarColor.BLUE, org.bukkit.boss.BarStyle.SEGMENTED_6);
        old.addPlayer(player);
        same.check("игрок у полосы", List.of(player), old.getPlayers());
        old.removeAll();
        same.check("полоса без игроков", true, old.getPlayers().isEmpty());
    }

    private void talk() {
        String[] heard = new String[1];
        Conversation talk = new ConversationFactory(plugin).withLocalEcho(false).withFirstPrompt(new StringPrompt() {
            @Override
            public String getPromptText(ConversationContext context) { return "Имя?"; }

            @Override
            public Prompt acceptInput(ConversationContext context, String input) {
                heard[0] = input;
                return Prompt.END_OF_CONVERSATION;
            }
        }).buildConversation(player);
        talk.begin();
        same.check("разговор идёт", true, player.isConversing());
        player.acceptConversationInput("Алекс");
        same.check("ответ услышан", "Алекс false", heard[0] + " " + player.isConversing());
    }

    private void snapshot() {
        var made = Bukkit.getEntityFactory().createEntitySnapshot("{id:\"minecraft:pig\",Health:3.0f}");
        same.check("снимок из строки", EntityType.PIG, made.getEntityType());
        var pig = (org.bukkit.entity.Pig) made.createEntity(new Location(world, -20, -59, -8));
        same.check("свинья из снимка", 3.0, pig.getHealth());
        pig.remove();
    }

    @EventHandler public void on(BrewingStartEvent e) {
        seen.add("варка " + e.getSource().getType());
        e.setBrewingTime(5);
    }
    @EventHandler public void on(VehicleBlockCollisionEvent e) { seen.add("удар " + e.getBlock().getType()); }
    @EventHandler public void on(VehicleEntityCollisionEvent e) {
        seen.add("касание " + e.getEntity().getType());
        e.setCancelled(true);
    }
    @EventHandler public void on(com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent e) {
        seen.add("слияние");
        e.setCancelled(true);
    }

    private void causes() {
        int y = world.getHighestBlockYAt(-13, 5) + 1;
        Location at = new Location(world, -12.7, y, 5.5);
        wall = world.getBlockAt(-12, y, 5);
        wall.setType(Material.BRICKS);
        var cart = world.spawn(at, RideableMinecart.class);
        cart.setVelocity(new Vector(0.4, 0, 0));
        spare.add(cart);
        Location calm = new Location(world, -16.5, y, 8.5);
        spare.add(world.spawn(calm, RideableMinecart.class));
        spare.add(world.spawn(calm.clone().add(0.4, 0, 0), RideableMinecart.class));
        Location orbs = new Location(world, -18.5, y, 13.5);
        for (int i = 0; i < 2; i++) {
            spare.add(world.spawn(orbs, ExperienceOrb.class, o -> o.setExperience(3)));
        }
        stand = world.getBlockAt(-15, y, 11);
        stand.setType(Material.BREWING_STAND);
        var brewer = ((org.bukkit.block.BrewingStand) stand.getState()).getInventory();
        ItemStack water = new ItemStack(Material.POTION);
        water.editMeta(org.bukkit.inventory.meta.PotionMeta.class,
                m -> m.setBasePotionType(org.bukkit.potion.PotionType.WATER));
        brewer.setItem(0, water);
        brewer.setIngredient(new ItemStack(Material.NETHER_WART));
        brewer.setFuel(new ItemStack(Material.BLAZE_POWDER));
    }

    /** Плагин из каталога {@code extra} грузится, работает и выгружается ({@code PlugMan}). */
    private void load() throws Exception {
        java.io.File[] jars = new java.io.File("extra").listFiles((d, n) -> n.endsWith(".jar"));
        if (jars == null || jars.length == 0) {
            return;
        }
        var plugins = Bukkit.getPluginManager();
        var loaded = plugins.loadPlugin(jars[0]);
        plugins.enablePlugin(loaded);
        same.check("плагин включён", true, loaded.isEnabled());
        same.check("плагин находится", loaded, plugins.getPlugin(loaded.getName()));
        same.check("команда плагина", true, Bukkit.getCommandMap().getCommand("hello") != null);
        try {
            plugins.loadPlugin(jars[0]);
            same.check("повторная загрузка", "исключение", "успех");
        } catch (org.bukkit.plugin.InvalidPluginException e) {
            same.check("повторная загрузка", true, true);
        }
        plugins.disablePlugin(loaded);
        same.check("плагин выключен", false, loaded.isEnabled());
    }

    /** Лимиты спавна: своё число мира не трогает сервер. */
    @SuppressWarnings("deprecation")
    private void limits() {
        var kind = org.bukkit.entity.SpawnCategory.AMBIENT;
        same.check("лимит по умолчанию", 15, world.getSpawnLimit(kind));
        world.setSpawnLimit(kind, 3);
        world.setTicksPerSpawns(kind, 20);
        same.check("свой лимит", 3, world.getSpawnLimit(kind));
        same.check("свой период", 20L, world.getTicksPerSpawns(kind));
        same.check("лимит сервера", 15, Bukkit.getSpawnLimit(kind));
        world.setSpawnLimit(kind, -1);
        same.check("лимит снят", 15, world.getSpawnLimit(kind));
        world.setTicksPerSpawns(kind, 1);
        int id = Bukkit.getUnsafe().nextEntityId(world);
        same.check("номера растут", true, Bukkit.getUnsafe().nextEntityId(world) > id);
        same.check("твёрдость камня", 1.5f, Material.STONE.getHardness());
        same.check("сундук нажимается", true, Material.CHEST.isInteractable());
        same.check("состояний плиты", 6, org.bukkit.block.BlockType.OAK_SLAB.createBlockDataStates().size());
    }

    /** Своя цель занимает ноги моба, снятие всех целей убирает и ванильные. */
    private void goals() {
        var goals = Bukkit.getMobGoals();
        walker = world.spawn(new Location(world, -20.5, world.getHighestBlockYAt(-21, 3) + 1, 3.5), Cow.class);
        // `Cow.registerGoals`: у каждой цели ключ `VanillaGoal`.
        same.check("ванильные цели видны", 8, goals.getAllGoals(walker).size());
        same.check("цель по ключу", true,
                goals.hasGoal(walker, com.destroystokyo.paper.entity.ai.VanillaGoal.WATER_AVOIDING_RANDOM_STROLL));
        goals.removeGoal(walker, com.destroystokyo.paper.entity.ai.VanillaGoal.PANIC);
        same.check("снята одна", 7, goals.getAllGoals(walker).size());
        goals.removeAllGoals(walker);
        same.check("целей нет", 0, goals.getAllGoals(walker).size());
        var key = com.destroystokyo.paper.entity.ai.GoalKey.of(Cow.class, new NamespacedKey(plugin, "walk"));
        goals.addGoal(walker, 1, new com.destroystokyo.paper.entity.ai.Goal<Cow>() {
            @Override public boolean shouldActivate() { return seen.add("цель спрошена"); }
            @Override public boolean shouldStayActive() { return ticks < 10; }
            @Override public void start() {
                seen.add("цель начата");
                walker.getPathfinder().moveTo(walker.getLocation().add(4, 0, 0), 1.2);
            }
            @Override public void tick() { ticks++; }
            @Override public void stop() { seen.add("цель окончена"); }
            @Override public com.destroystokyo.paper.entity.ai.GoalKey<Cow> getKey() { return key; }
            @Override public java.util.EnumSet<com.destroystokyo.paper.entity.ai.GoalType> getTypes() {
                return java.util.EnumSet.of(com.destroystokyo.paper.entity.ai.GoalType.MOVE);
            }
        });
        same.check("цель на месте", true, goals.hasGoal(walker, key));
        walker.setAware(false);
        same.check("осознанность", false, walker.isAware());
        walker.setAware(true);
    }

    private void crowd() {
        Location at = new Location(world, -12.5, world.getHighestBlockYAt(-13, 11) + 1, 11.5);
        left = world.spawn(at, Cow.class);
        right = world.spawn(at.clone().add(0.1, 0, 0), Cow.class);
    }

    /** Через две секунды коровы, стоявшие в одной точке, разошлись. */
    void later() {
        part("толкотня", () -> {
            double apart = left.getLocation().distance(right.getLocation());
            same.check("коровы разошлись", true, apart > 0.5);
            left.remove();
            right.remove();
        });
        part("цели мобов", () -> {
            for (String line : List.of("цель начата", "цель окончена")) {
                same.check(line, true, seen.contains(line));
            }
            same.check("корова пошла за целью", true, walker.getLocation().getX() > -19.5);
            walker.remove();
        });
        part("события мира", () -> {
            for (String line : List.of("варка NETHER_WART", "удар BRICKS", "касание MINECART", "слияние")) {
                same.check(line, true, seen.contains(line));
            }
            same.check("сферы не слились", 2, (int) spare.stream()
                    .filter(e -> e instanceof ExperienceOrb && e.isValid()).count());
            var brewer = ((org.bukkit.block.BrewingStand) stand.getState()).getInventory();
            same.check("остаток варки", 0, ((org.bukkit.block.BrewingStand) stand.getState()).getBrewingTime());
            same.check("срок варки из события", org.bukkit.potion.PotionType.AWKWARD,
                    ((org.bukkit.inventory.meta.PotionMeta) brewer.getItem(0).getItemMeta()).getBasePotionType());
            HandlerList.unregisterAll(this);
            spare.forEach(org.bukkit.entity.Entity::remove);
            stand.setType(Material.AIR);
            wall.setType(Material.AIR);
        });
    }
}
