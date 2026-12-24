package dev.chunkwake.eventprobe;

import org.bukkit.Color;
import org.bukkit.FireworkEffect;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.*;
import org.bukkit.entity.minecart.StorageMinecart;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.PotionMeta;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.util.Vector;

/** Взрывчатка, снаряды, облака, вагонетки: свойства читаются обратно и действуют. */
final class EntitiesCheck {
    /** Как {@code ApiCheck.same}. */
    interface Same {
        void check(String what, Object want, Object got);
    }

    private final Player player;
    private final World world;
    private final Same same;
    private Block near;
    private Block far;
    private Firework rocket;
    private Item eternal;
    private Item stick;
    private Block fired;
    private Block spared;

    EntitiesCheck(Player player, Same same) {
        this.player = player;
        this.world = player.getWorld();
        this.same = same;
    }

    private Location at(double x, double y, double z) {
        return new Location(world, x, y, z);
    }

    void start() {
        // Земля под ТНТ: у одного мощность 0, у другого своя.
        near = world.getBlockAt(60, 120, 60);
        far = world.getBlockAt(60, 120, 40);
        near.setType(Material.GLASS);
        far.setType(Material.GLASS);
        TNTPrimed quiet = world.spawn(at(60.5, 121, 60.5), TNTPrimed.class, t -> {
            t.setYield(0);
            t.setFuseTicks(4);
            t.setSource(player);
        });
        same.check("ТНТ: мощность", 0f, quiet.getYield());
        same.check("ТНТ: источник", player, quiet.getSource());
        same.check("ТНТ: без огня", false, quiet.isIncendiary());
        TNTPrimed loud = world.spawn(at(60.5, 121, 40.5), TNTPrimed.class, t -> t.setFuseTicks(4));
        same.check("ТНТ: обычная мощность", 4f, loud.getYield());
        same.check("ТНТ: обёртка", true, loud instanceof Explosive);

        fired = world.getBlockAt(-40, 120, 40);
        spared = world.getBlockAt(-40, 120, 60);
        fired.setType(Material.GLASS);
        spared.setType(Material.GLASS);
        for (Block b : new Block[] {fired, spared}) {
            Fireball ball = world.spawn(b.getLocation().add(0.5, 4, 0.5), LargeFireball.class, f -> {
                f.setYield(b == fired ? 2 : 0);
                f.setIsIncendiary(false);
                f.setDirection(new Vector(0, -1, 0));
                f.setVelocity(new Vector(0, -0.5, 0));
            });
            same.check("шар: мощность", b == fired ? 2f : 0f, ball.getYield());
            same.check("шар: без огня", false, ball.isIncendiary());
        }
        Fireball plain = world.spawn(at(90, 200, 60), LargeFireball.class);
        same.check("шар: по умолчанию", "1.0 true", plain.getYield() + " " + plain.isIncendiary());
        plain.remove();

        rocket = world.spawn(at(-50, 120, -40), Firework.class, f -> {
            var meta = f.getFireworkMeta();
            meta.addEffect(FireworkEffect.builder().withColor(Color.RED).build());
            meta.setPower(3);
            f.setFireworkMeta(meta);
        });
        same.check("фейерверк: эффект", 1, rocket.getFireworkMeta().getEffectsSize());
        same.check("фейерверк: срок", true, rocket.getTicksToDetonate() >= 40);
        same.check("фейерверк: цел", false, rocket.isDetonated());
        rocket.detonate();

        AreaEffectCloud cloud = world.spawn(at(110, 120, 60), AreaEffectCloud.class, c -> {
            c.addCustomEffect(new PotionEffect(PotionEffectType.SPEED, 200, 1), true);
            c.setSource(player);
        });
        same.check("облако: эффект", "speed 1 200", cloud.getCustomEffects().stream()
                .map(e -> e.getType().getKey().getKey() + " " + e.getAmplifier() + " " + e.getDuration())
                .findFirst().orElse(null));
        same.check("облако: повтор без замены", false,
                cloud.addCustomEffect(new PotionEffect(PotionEffectType.SPEED, 1, 0), false));
        same.check("облако: хозяин", player, cloud.getSource());
        same.check("облако: снят эффект", true, cloud.removeCustomEffect(PotionEffectType.SPEED));
        same.check("облако: пусто", false, cloud.hasCustomEffects());
        cloud.remove();

        Arrow arrow = world.spawn(at(112, 150, 60), Arrow.class);
        same.check("стрела: добавлен яд", true,
                arrow.addCustomEffect(new PotionEffect(PotionEffectType.POISON, 60, 0), true));
        same.check("стрела: яд", true, arrow.hasCustomEffect(PotionEffectType.POISON));
        arrow.remove();

        ItemStack potion = new ItemStack(Material.SPLASH_POTION);
        PotionMeta heal = (PotionMeta) potion.getItemMeta();
        heal.setBasePotionType(org.bukkit.potion.PotionType.HEALING);
        potion.setItemMeta(heal);
        ThrownPotion thrown = world.spawn(at(114, 150, 60), SplashPotion.class, p -> p.setItem(potion));
        same.check("зелье: предмет", potion, thrown.getItem());
        same.check("зелье: эффекты", PotionEffectType.INSTANT_HEALTH,
                thrown.getEffects().stream().map(PotionEffect::getType).findFirst().orElse(null));
        thrown.remove();
        Snowball ball = world.spawn(at(116, 150, 60), Snowball.class);
        same.check("снежок: предмет", Material.SNOWBALL, ball.getItem().getType());
        ball.setItem(new ItemStack(Material.DIAMOND));
        same.check("снежок: алмаз", Material.DIAMOND, ball.getItem().getType());
        ball.remove();

        eternal = world.dropItem(at(20, 200, 60), new ItemStack(Material.STICK));
        eternal.setGravity(false);
        eternal.setUnlimitedLifetime(true);
        eternal.setCanMobPickup(false);
        eternal.setThrower(player.getUniqueId());
        same.check("предмет: вечный", "true false", eternal.isUnlimitedLifetime() + " " + eternal.willAge());
        same.check("предмет: мобам нельзя", false, eternal.canMobPickup());
        same.check("предмет: бросивший", player.getUniqueId(), eternal.getThrower());
        same.check("предмет: без хозяина", null, eternal.getOwner());

        Minecart cart = world.spawn(at(130, 120, 60), Minecart.class);
        same.check("вагонетка: скорость", 0.4, cart.getMaxSpeed());
        cart.setMaxSpeed(1.5);
        cart.setSlowWhenEmpty(false);
        cart.setDerailedVelocityMod(new Vector(1, 1, 1));
        same.check("вагонетка: быстрее", 1.5, cart.getMaxSpeed());
        same.check("вагонетка: не тормозит", false, cart.isSlowWhenEmpty());
        same.check("вагонетка: вне рельсов", new Vector(1, 1, 1), cart.getDerailedVelocityMod());
        same.check("вагонетка: пустой блок", Material.AIR, cart.getDisplayBlockData().getMaterial());
        cart.setDisplayBlockData(Material.GOLD_BLOCK.createBlockData());
        cart.setDisplayBlockOffset(9);
        same.check("вагонетка: блок", "GOLD_BLOCK 9",
                cart.getDisplayBlockData().getMaterial() + " " + cart.getDisplayBlockOffset());
        cart.remove();
        StorageMinecart chest = world.spawn(at(132, 120, 60), StorageMinecart.class);
        same.check("вагонетка с сундуком", "CHEST 8",
                chest.getDisplayBlockData().getMaterial() + " " + chest.getDisplayBlockOffset());
        chest.remove();
        Boat boat = (Boat) world.spawnEntity(at(134, 120, 60), EntityType.SPRUCE_BOAT);
        same.check("лодка", "SPRUCE_BOAT IN_AIR", boat.getBoatMaterial() + " " + boat.getStatus());
        boat.remove();

        Wolf wolf = world.spawn(at(140, 200, 60), Wolf.class);
        wolf.setAngry(true);
        same.check("волк: злой", true, wolf.isAngry());
        wolf.setAngry(false);
        same.check("волк: добрый", false, wolf.isAngry());
        same.check("волк: добыча вида", "minecraft:entities/wolf",
                wolf.getLootTable() == null ? null : wolf.getLootTable().getKey().toString());
        wolf.remove();
        PigZombie pigman = world.spawn(at(142, 200, 60), PigZombie.class);
        pigman.setAngry(true);
        same.check("пиглин: злость", true, pigman.getAnger() > 380);
        pigman.remove();

        same.check("зелье: тип", "2 true true", org.bukkit.potion.PotionType.SWIFTNESS.getMaxLevel() + " "
                + org.bukkit.potion.PotionType.SWIFTNESS.isExtendable() + " "
                + org.bukkit.potion.PotionType.HEALING.isInstant());
        int view = world.getViewDistance();
        world.setViewDistance(view + 2);
        world.setSimulationDistance(view + 1);
        same.check("дальность мира", (view + 2) + " " + (view + 2) + " " + (view + 1),
                world.getViewDistance() + " " + player.getViewDistance() + " " + world.getSimulationDistance());

        same.check("пустой снимок чанка", Material.AIR,
                world.getEmptyChunkSnapshot(0, 0, false, false).getBlockType(1, 100, 1));
        same.check("игрок: предмет в руке", player.getInventory().getItemInMainHand(), player.getWeapon());
        stick = world.dropItem(new Location(world, 0.5, 131, 40.5), new ItemStack(Material.STICK));
        stick.setVelocity(new Vector());
        world.getBlockAt(0, 129, 40).setType(Material.GLASS);

        // Колонка далеко от игрока: снимок сам загружает чанк.
        same.check("снимок незагруженного чанка", true,
                world.getChunkAt(300, 300).getChunkSnapshot().getBlockType(0, world.getMinHeight(), 0) != null);
    }

    void later() {
        same.check("предмет на земле", "true 130.0", stick.isOnGround() + " " + stick.getLocation().getY());
        same.check("предмет: прожил", true, stick.getTicksLived() > 30);
        stick.remove();
        world.getBlockAt(0, 129, 40).setType(Material.AIR);
        same.check("ТНТ с мощностью 0 блок не тронул", Material.GLASS, near.getType());
        same.check("обычный ТНТ сломал", Material.AIR, far.getType());
        same.check("шар мощностью 2 сломал", Material.AIR, fired.getType());
        same.check("шар мощностью 0 блок не тронул", Material.GLASS, spared.getType());
        same.check("фейерверк взорвался", false, rocket.isValid());
        same.check("вечный предмет не стареет", true, eternal.isUnlimitedLifetime() && eternal.isValid());
        eternal.remove();
        near.setType(Material.AIR);
        spared.setType(Material.AIR);
    }
}
