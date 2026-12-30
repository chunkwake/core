package dev.chunkwake.eventprobe;

import java.util.function.Consumer;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.attribute.Attribute;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.entity.Cow;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Spider;
import org.bukkit.entity.Zombie;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.plugin.Plugin;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** Чары удара и обуви, износ брони, проклятия и переход сущностей в другой мир. */
final class EnchantCheck {
    private static final int Y = 150;

    private final Plugin plugin;
    private final Player player;
    private final SettingsCheck.Same same;
    private final World world;
    private int at;

    EnchantCheck(Plugin plugin, Player player, SettingsCheck.Same same) {
        this.plugin = plugin;
        this.player = player;
        this.same = same;
        this.world = player.getWorld();
    }

    /** Следующий шаг через {@code ticks} после прошлого. */
    private void then(int ticks, String name, Runnable step) {
        at += ticks;
        Bukkit.getScheduler().runTaskLater(plugin, () -> {
            try {
                step.run();
            } catch (Throwable t) {
                same.check(name, "без исключений", t + " @ " + t.getStackTrace()[0]);
            }
        }, at);
    }

    void run(Consumer<String> done) {
        then(1, "площадка", this::stage);
        strike();
        thorns();
        curse();
        armor();
        boots();
        travel();
        then(2, "итог", () -> {
            player.getInventory().clear();
            done.accept("enchants done");
        });
    }

    private void stage() {
        for (int x = -4; x < 12; x++) {
            for (int z = -4; z < 12; z++) {
                world.getBlockAt(x, Y, z).setType(Material.STONE);
            }
        }
        player.setGameMode(GameMode.SURVIVAL);
        player.getInventory().clear();
        player.teleport(new Location(world, 0.5, Y + 1, 0.5));
        player.setHealth(20);
        player.clearActivePotionEffects();
    }

    private <T extends LivingEntity> T dummy(Class<T> kind, double x, double z) {
        return world.spawn(new Location(world, x, Y + 1, z), kind, e -> {
            e.setAI(false);
            e.setRemoveWhenFarAway(false);
            e.getEquipment().clear();
            e.addPotionEffect(new PotionEffect(PotionEffectType.FIRE_RESISTANCE, 100000, 0));
            if (e instanceof Zombie z1) {
                z1.setAdult();
            }
            e.getAttribute(Attribute.MAX_HEALTH).setBaseValue(100);
            e.setHealth(100);
        });
    }

    private void hold(Material type, Enchantment enchantment, int level) {
        ItemStack item = new ItemStack(type);
        if (enchantment != null) {
            item.addUnsafeEnchantment(enchantment, level);
        }
        player.getInventory().setItemInMainHand(item);
    }

    private Zombie zombie;
    private Spider spider;

    private void strike() {
        then(5, "цели", () -> {
            zombie = dummy(Zombie.class, 2.5, 0.5);
            // Дальше взмаха по зомби: хитбоксы иначе касаются ровно по границе.
            spider = dummy(Spider.class, 0.5, 3.0);
            hold(Material.DIAMOND_SWORD, Enchantment.SMITE, 5);
        });
        then(25, "Небесная кара", () -> player.attack(zombie));
        then(3, "Небесная кара", () -> {
            double lost = 100 - zombie.getHealth();
            // 7 урона меча и 12.5 чар против двух очков брони.
            same.check("Небесная кара по нежити", 19.2, Math.round(lost * 10) / 10.0);
            zombie.remove();
        });
        then(25, "Небесная кара мимо", () -> player.attack(spider));
        then(3, "Небесная кара мимо", () -> {
            same.check("Небесная кара по пауку молчит", 7.0, Math.round((100 - spider.getHealth()) * 10) / 10.0);
            spider.setHealth(100);
            hold(Material.DIAMOND_SWORD, Enchantment.BANE_OF_ARTHROPODS, 4);
        });
        then(25, "Бич членистоногих", () -> player.attack(spider));
        then(3, "Бич членистоногих", () -> {
            same.check("Бич членистоногих", 17.0, Math.round((100 - spider.getHealth()) * 10) / 10.0);
            PotionEffect slow = spider.getPotionEffect(PotionEffectType.SLOWNESS);
            same.check("Бич замедляет", true, slow != null && slow.getAmplifier() == 3);
            spider.removePotionEffect(PotionEffectType.FIRE_RESISTANCE);
            hold(Material.DIAMOND_SWORD, Enchantment.FIRE_ASPECT, 2);
        });
        then(25, "Заговор огня", () -> player.attack(spider));
        then(3, "Заговор огня", () -> {
            int fire = spider.getFireTicks();
            same.check("Заговор огня II жжёт 8 секунд", true, fire > 140 && fire <= 160);
            spider.remove();
        });
    }

    private double before;

    private void thorns() {
        then(2, "Шипы", () -> {
            zombie = dummy(Zombie.class, 2.5, 0.5);
            ItemStack plate = new ItemStack(Material.IRON_CHESTPLATE);
            plate.addUnsafeEnchantment(Enchantment.THORNS, 10);
            zombie.getEquipment().setChestplate(plate);
            hold(Material.STICK, null, 0);
            player.setHealth(20);
            before = player.getHealth();
        });
        then(25, "Шипы", () -> {
            same.check("нагрудник зомби в атрибуте", 8.0, zombie.getAttribute(Attribute.ARMOR).getValue());
            player.attack(zombie);
        });
        then(4, "Шипы", () -> {
            double lost = before - player.getHealth();
            same.check("Шипы колют бьющего", true, lost >= 1 && lost <= 5);
            same.check("Шипы изнашивают броню на 2", 2,
                    ((Damageable) zombie.getEquipment().getChestplate().getItemMeta()).getDamage());
            player.setHealth(20);
            before = 20;
            zombie.damage(1, player);
            zombie.addPotionEffect(new PotionEffect(PotionEffectType.SPEED, 400, 2));
            same.check("эффект моба виден", 2, zombie.getPotionEffect(PotionEffectType.SPEED).getAmplifier());
            zombie.removePotionEffect(PotionEffectType.SPEED);
            same.check("эффект моба снят", false, zombie.hasPotionEffect(PotionEffectType.SPEED));
        });
        then(4, "Шипы", () -> {
            same.check("damage() плагина чары не будит", 20.0, player.getHealth());
            zombie.remove();
        });
    }

    private void curse() {
        then(1, "Проклятие утраты", () -> {
            zombie = dummy(Zombie.class, 5.5, 5.5);
            ItemStack helmet = new ItemStack(Material.GOLDEN_HELMET);
            helmet.addUnsafeEnchantment(Enchantment.VANISHING_CURSE, 1);
            zombie.getEquipment().setHelmet(helmet);
            zombie.getEquipment().setBoots(new ItemStack(Material.GOLDEN_BOOTS));
            zombie.getEquipment().setHelmetDropChance(2);
            zombie.getEquipment().setBootsDropChance(2);
            zombie.damage(10000, player);
        });
        then(5, "Проклятие утраты", () -> {
            var near = world.getNearbyEntities(new Location(world, 5.5, Y + 1, 5.5), 3, 3, 3);
            same.check("ботинки выпали", 1L, near.stream().filter(e -> e instanceof Item i
                    && i.getItemStack().getType() == Material.GOLDEN_BOOTS).count());
            same.check("проклятый шлем исчез", 0L, near.stream().filter(e -> e instanceof Item i
                    && i.getItemStack().getType() == Material.GOLDEN_HELMET).count());
        });
    }

    private void armor() {
        then(20, "износ брони", () -> {
            player.getInventory().setChestplate(new ItemStack(Material.DIAMOND_CHESTPLATE));
            player.getInventory().setBoots(new ItemStack(Material.DIAMOND_BOOTS));
            player.setHealth(20);
            zombie = dummy(Zombie.class, 2.5, 0.5);
        });
        then(5, "износ брони", () -> zombie.attack(player));
        then(5, "износ брони", () -> {
            same.check("удар моба ранит", true, player.getHealth() < 20);
            same.check("броня изнашивается", "1 1", worn(EquipmentSlot.CHEST) + " " + worn(EquipmentSlot.FEET));
            player.setHealth(20);
            before = 20;
        });
        then(20, "падение", () -> player.damage(5,
                org.bukkit.damage.DamageSource.builder(org.bukkit.damage.DamageType.FALL).build()));
        then(4, "падение", () -> {
            same.check("падение обходит броню", 15.0, player.getHealth());
            same.check("и не изнашивает её", "1 1", worn(EquipmentSlot.CHEST) + " " + worn(EquipmentSlot.FEET));
            zombie.remove();
            player.setHealth(20);
        });
    }

    private int worn(EquipmentSlot slot) {
        ItemStack item = player.getInventory().getItem(slot);
        return item.getItemMeta() instanceof Damageable d ? d.getDamage() : -1;
    }

    private void boots() {
        then(1, "Скорость души", () -> {
            for (int x = 6; x < 10; x++) {
                for (int z = -3; z < 1; z++) {
                    world.getBlockAt(x, Y, z).setType(Material.SOUL_SAND);
                }
            }
            ItemStack boots = new ItemStack(Material.DIAMOND_BOOTS);
            boots.addUnsafeEnchantment(Enchantment.SOUL_SPEED, 3);
            player.getInventory().setBoots(boots);
            player.teleport(new Location(world, 8.5, Y + 0.875, -1.5));
        });
        then(10, "Скорость души", () -> {
            double v = player.getAttribute(Attribute.MOVEMENT_SPEED).getValue();
            same.check("Скорость души III", 0.1615, Math.round(v * 10000) / 10000.0);
            world.getBlockAt(3, Y + 1, 3).setType(Material.ICE);
            player.teleport(new Location(world, 0.5, Y + 1, 3.5));
        });
        then(10, "Скорость души", () -> {
            double v = player.getAttribute(Attribute.MOVEMENT_SPEED).getValue();
            if (player.isOnGround()) {
                same.check("вне песка душ", 0.1, Math.round(v * 10000) / 10000.0);
            }
            player.getInventory().setItemInMainHand(new ItemStack(Material.DIAMOND_PICKAXE));
            player.breakBlock(world.getBlockAt(3, Y + 1, 3));
        });
        then(5, "лёд", () -> {
            same.check("сломанный лёд тает", Material.WATER, world.getBlockAt(3, Y + 1, 3).getType());
            world.getBlockAt(3, Y + 1, 3).setType(Material.AIR);
        });
    }

    private Cow cow;
    private Item item;

    private void travel() {
        World nether = Bukkit.getWorlds().stream()
                .filter(w -> w.getEnvironment() == World.Environment.NETHER).findFirst().orElse(null);
        then(1, "переход", () -> {
            cow = dummy(Cow.class, 4.5, 4.5);
            cow.customName(net.kyori.adventure.text.Component.text("Путница"));
            item = world.dropItem(new Location(world, 5.5, Y + 1, 4.5), new ItemStack(Material.EMERALD, 3));
            nether.getChunkAt(0, 0).addPluginChunkTicket(plugin);
        });
        then(20, "переход", () -> {
            same.check("корова ушла", true, cow.teleport(new Location(nether, 4.5, 120, 4.5)));
            same.check("предмет ушёл", true, item.teleport(new Location(nether, 6.5, 120, 4.5)));
        });
        then(10, "переход", () -> {
            same.check("корова в Незере", nether, cow.getWorld());
            same.check("предмет в Незере", nether, item.getWorld());
            same.check("живы", "true true", cow.isValid() + " " + item.isValid());
            same.check("имя сохранилось", true, cow.customName() != null);
            same.check("по UUID та же", cow, Bukkit.getEntity(cow.getUniqueId()));
            same.check("стопка цела", 3, item.getItemStack().getAmount());
            cow.teleport(new Location(world, 4.5, Y + 1, 4.5));
        });
        then(10, "переход", () -> {
            same.check("корова вернулась", world, cow.getWorld());
            cow.remove();
            item.remove();
            nether.getChunkAt(0, 0).removePluginChunkTicket(plugin);
        });
    }
}
