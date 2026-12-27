package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.ThreadLocalRandom;
import net.kyori.adventure.util.TriState;
import org.bukkit.Bukkit;
import org.bukkit.Color;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.TreeSpecies;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.*;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.FireworkMeta;
import org.bukkit.inventory.meta.PotionMeta;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;
import org.bukkit.projectiles.ProjectileSource;
import org.bukkit.util.Vector;

/**
 * Продолжение {@link SpeciesFacets} и {@link ObjectFacets}: взрывчатка,
 * снаряды с предметом, вагонетки, лодки, злость и общие мелочи мобов.
 */
final class MoreFacets {
    private MoreFacets() {}

    static void add(Class<?> cls, Facet.Ctx c, List<Object> out) {
        if (Fireball.class.isAssignableFrom(cls)) out.add(new FireballFacet(c));
        if (TNTPrimed.class.isAssignableFrom(cls)) out.add(new TntFacet(c));
        if (Firework.class.isAssignableFrom(cls)) out.add(new FireworkFacet(c));
        if (ThrownPotion.class.isAssignableFrom(cls)) out.add(new PotionFacet(c));
        if (ThrowableProjectile.class.isAssignableFrom(cls)) out.add(new ThrownFacet(c));
        if (AreaEffectCloud.class.isAssignableFrom(cls)) out.add(new CloudFacet(c));
        if (AbstractArrow.class.isAssignableFrom(cls)) out.add(new ArrowBlockFacet(c));
        if (Arrow.class.isAssignableFrom(cls)) out.add(new ArrowEffectsFacet(c));
        if (Item.class.isAssignableFrom(cls)) out.add(new ItemFacet(c));
        if (Minecart.class.isAssignableFrom(cls)) out.add(new CartFacet(c));
        if (Boat.class.isAssignableFrom(cls)) out.add(new BoatFacet(c));
        if (Wolf.class.isAssignableFrom(cls)) out.add(new WolfFacet(c));
        if (PigZombie.class.isAssignableFrom(cls)) out.add(new PigZombieFacet(c));
        if (Guardian.class.isAssignableFrom(cls)) out.add(new GuardianFacet(c));
        if (Steerable.class.isAssignableFrom(cls)) out.add(new SteerableFacet(c));
        if (Frog.class.isAssignableFrom(cls)) out.add(new FrogFacet(c));
        if (AbstractSkeleton.class.isAssignableFrom(cls) || Zombie.class.isAssignableFrom(cls)) {
            out.add(new SunFacet(c));
        }
    }

    /** Общее для любого моба: в хвосте цепочки, после {@link LivingFacet}. */
    static void tail(Class<?> cls, Facet.Ctx c, List<Object> out) {
        if (Mob.class.isAssignableFrom(cls)) out.add(new MobFacet(c));
        if (LivingEntity.class.isAssignableFrom(cls)) out.add(new HandsFacet(c));
        out.add(new AnyFacet(c));
    }

    private static ItemStack stack(Object line) {
        return line instanceof String text && !text.isEmpty() ? ItemBridge.parse(text) : null;
    }

    private static String line(ItemStack stack) {
        return stack == null || stack.getType().isAir() ? "" : ItemBridge.line(stack);
    }

    private static Entity entity(UUID id) {
        return id == null ? null : Bukkit.getEntity(id);
    }

    private static Vector vector(List<?> v, double absent) {
        return v.size() == 3
                ? new Vector(((Number) v.get(0)).doubleValue(), ((Number) v.get(1)).doubleValue(),
                        ((Number) v.get(2)).doubleValue())
                : new Vector(absent, absent, absent);
    }

    private static List<Double> list(Vector v) {
        SpeciesFacets.need(v);
        return List.of(v.getX(), v.getY(), v.getZ());
    }

    static final class FireballFacet extends Facet {
        FireballFacet(Ctx c) { super(c); }
        public float getYield() { return nbt.has("cw.power") ? nbt.f("cw.power") : 1; }
        public void setYield(float yield) { nbt.write("cw.power", yield); }
        public boolean isIncendiary() {
            return nbt.has("cw.fire") ? nbt.bool("cw.fire") : !(c.api.get() instanceof WitherSkull);
        }
        public void setIsIncendiary(boolean fire) { nbt.write("cw.fire", fire); }
        /** {@code CraftFireball}: ускорение снаряда — его же скорость. */
        public Vector getAcceleration() { return c.api.get().getVelocity(); }
        public Vector getDirection() { return getAcceleration(); }
        public Vector getPower() { return getAcceleration(); }
        public void setAcceleration(Vector v) { c.api.get().setVelocity(SpeciesFacets.need(v)); }
        public void setPower(Vector v) { setAcceleration(v); }
        public void setDirection(Vector direction) {
            Vector now = getAcceleration();
            setAcceleration(SpeciesFacets.need(direction).isZero() ? direction
                    : direction.clone().normalize().multiply(now.length()));
        }
        public ItemStack getDisplayItem() { return stack(nbt.read().get("cw.item")); }
        public void setDisplayItem(ItemStack item) { nbt.write("cw.item", line(SpeciesFacets.need(item))); }
        public boolean isCharged() { return nbt.bool("dangerous"); }
    }

    static final class TntFacet extends Facet {
        TntFacet(Ctx c) { super(c); }
        public float getYield() { return nbt.f("cw.power"); }
        public void setYield(float yield) { nbt.write("cw.power", yield); }
        public boolean isIncendiary() { return nbt.bool("cw.fire"); }
        public void setIsIncendiary(boolean fire) { nbt.write("cw.fire", fire); }
        public Entity getSource() { return entity(nbt.uuid("cw.owner")); }
        public void setSource(Entity source) {
            nbt.write("cw.owner", source instanceof LivingEntity ? source.getUniqueId().toString() : "");
        }
        /** Сервер показывает только обычный ТНТ. */
        public BlockData getBlockData() { return Material.TNT.createBlockData(); }
    }

    static final class FireworkFacet extends Facet {
        FireworkFacet(Ctx c) { super(c); }
        public ItemStack getItem() {
            ItemStack item = stack(nbt.read().get("cw.item"));
            return item == null ? new ItemStack(Material.FIREWORK_ROCKET) : item;
        }
        public void setItem(ItemStack item) {
            ItemStack now = item == null ? new ItemStack(Material.FIREWORK_ROCKET) : item;
            int shots = now.getItemMeta() instanceof FireworkMeta m ? m.getEffectsSize() : 0;
            nbt.write("cw.item", line(now), "cw.explosions", Math.min(shots, 255));
        }
        public FireworkMeta getFireworkMeta() { return (FireworkMeta) getItem().getItemMeta(); }
        public void setFireworkMeta(FireworkMeta meta) {
            ItemStack item = getItem();
            item.setItemMeta(SpeciesFacets.need(meta));
            setItem(item);
            var random = ThreadLocalRandom.current();
            int power = meta.hasPower() ? meta.getPower() : 1;
            setTicksToDetonate(10 * (1 + power) + random.nextInt(6) + random.nextInt(7));
        }
        public int getTicksFlown() { return nbt.i("life"); }
        public void setTicksFlown(int ticks) { nbt.write("life", ticks); }
        public int getTicksToDetonate() { return nbt.i("LifeTime"); }
        public void setTicksToDetonate(int ticks) { nbt.write("LifeTime", ticks); }
        public boolean setLife(int ticks) {
            if (ticks < 0) throw new IllegalArgumentException("ticks must be greater than or equal to 0");
            if (isDetonated()) return false;
            setTicksFlown(ticks);
            return true;
        }
        public boolean setMaxLife(int ticks) {
            if (ticks <= 0) throw new IllegalArgumentException("ticks must be greater than 0");
            if (isDetonated()) return false;
            setTicksToDetonate(ticks);
            return true;
        }
        public void detonate() { setLife(getTicksToDetonate() + 1); }
        public boolean isDetonated() { return !nbt.present() || getTicksFlown() > getTicksToDetonate(); }
        public LivingEntity getAttachedTo() {
            return entity(nbt.uuid("cw.attached")) instanceof LivingEntity e ? e : null;
        }
        public boolean setAttachedTo(LivingEntity e) {
            if (isDetonated()) return false;
            nbt.write("cw.attached", e == null ? "" : e.getUniqueId().toString());
            return true;
        }
        public UUID getSpawningEntity() { return nbt.uuid("cw.owner"); }
    }

    static class ThrownFacet extends Facet {
        ThrownFacet(Ctx c) { super(c); }
        public ItemStack getItem() { return stack(nbt.read().get("cw.item")); }
        public void setItem(ItemStack item) { nbt.write("cw.item", line(SpeciesFacets.need(item))); }
    }

    static final class PotionFacet extends ThrownFacet {
        PotionFacet(Ctx c) { super(c); }
        public PotionMeta getPotionMeta() {
            return getItem() instanceof ItemStack item && item.getItemMeta() instanceof PotionMeta m ? m : null;
        }
        public void setPotionMeta(PotionMeta meta) {
            ItemStack item = getItem();
            if (item != null) {
                item.setItemMeta(meta == null ? null : meta.clone());
                setItem(item);
            }
        }
        public Collection<PotionEffect> getEffects() {
            PotionMeta meta = getPotionMeta();
            return meta == null ? List.of() : meta.getAllEffects();
        }
    }

    /** Эффекты списком строк {@code cw.effects}: «имя уровень тики фон частицы значок». */
    abstract static class EffectsFacet extends Facet {
        EffectsFacet(Ctx c) { super(c); }

        public List<PotionEffect> getCustomEffects() {
            List<PotionEffect> out = new ArrayList<>();
            for (Object o : nbt.list("cw.effects")) {
                String[] f = String.valueOf(o).split(" ");
                PotionEffectType type = f.length < 6 ? null
                        : org.bukkit.Registry.MOB_EFFECT.get(NamespacedKey.fromString(f[0]));
                if (type != null) {
                    out.add(new PotionEffect(type, Integer.parseInt(f[2]), Integer.parseInt(f[1]),
                            f[3].equals("1"), f[4].equals("1"), f[5].equals("1")));
                }
            }
            return List.copyOf(out);
        }

        final void store(List<PotionEffect> effects) {
            nbt.write("cw.effects", effects.stream().map(e -> e.getType().getKey() + " " + e.getAmplifier() + " "
                    + e.getDuration() + (e.isAmbient() ? " 1" : " 0") + (e.hasParticles() ? " 1" : " 0")
                    + (e.hasIcon() ? " 1" : " 0")).toList());
        }

        public boolean hasCustomEffects() { return !getCustomEffects().isEmpty(); }
        public boolean hasCustomEffect(PotionEffectType type) {
            return getCustomEffects().stream().anyMatch(e -> e.getType().equals(type));
        }
        public boolean addCustomEffect(PotionEffect effect, boolean override) {
            if (hasCustomEffect(effect.getType()) && !override) {
                return false;
            }
            List<PotionEffect> all = new ArrayList<>(getCustomEffects());
            all.removeIf(e -> e.getType().equals(effect.getType()));
            all.add(effect);
            store(all);
            return true;
        }
        public boolean removeCustomEffect(PotionEffectType type) {
            List<PotionEffect> all = new ArrayList<>(getCustomEffects());
            boolean had = all.removeIf(e -> e.getType().equals(type));
            if (had) {
                store(all);
            }
            return had;
        }
        public void clearCustomEffects() { store(List.of()); }
        /** Основа зелья на сервере уже развёрнута в эффекты. */
        public PotionType getBasePotionType() { return null; }
        public void setBasePotionType(PotionType type) { store(type == null ? List.of() : type.getPotionEffects()); }
        public Color getColor() {
            List<PotionEffect> all = getCustomEffects();
            return all.isEmpty() ? null : all.getFirst().getType().getColor();
        }
    }

    static final class CloudFacet extends EffectsFacet {
        CloudFacet(Ctx c) { super(c); }
        @Override public Color getColor() {
            Color color = super.getColor();
            return color == null ? Color.fromRGB(0x385DC6) : color;
        }
        public UUID getOwnerUniqueId() { return nbt.uuid("cw.owner"); }
        public void setOwnerUniqueId(UUID owner) { nbt.write("cw.owner", owner == null ? "" : owner.toString()); }
        public ProjectileSource getSource() {
            return entity(getOwnerUniqueId()) instanceof ProjectileSource s ? s : null;
        }
        public void setSource(ProjectileSource source) {
            setOwnerUniqueId(source instanceof LivingEntity e ? e.getUniqueId() : null);
        }
    }

    static final class ArrowBlockFacet extends Facet {
        ArrowBlockFacet(Ctx c) { super(c); }
        /** {@code AbstractArrow.getInBlockPos}: блок, в который смотрит остриё. */
        public org.bukkit.block.Block getAttachedBlock() {
            List<org.bukkit.block.Block> all = getAttachedBlocks();
            return all.isEmpty() ? null : all.getFirst();
        }
        public List<org.bukkit.block.Block> getAttachedBlocks() {
            if (!(c.api.get() instanceof AbstractArrow arrow) || !arrow.isInBlock()) return List.of();
            org.bukkit.block.Block here = arrow.getLocation().getBlock();
            if (here.isSolid()) return List.of(here);
            var out = new ArrayList<org.bukkit.block.Block>();
            for (var face : new org.bukkit.block.BlockFace[] {org.bukkit.block.BlockFace.DOWN,
                    org.bukkit.block.BlockFace.UP, org.bukkit.block.BlockFace.NORTH, org.bukkit.block.BlockFace.SOUTH,
                    org.bukkit.block.BlockFace.WEST, org.bukkit.block.BlockFace.EAST}) {
                org.bukkit.block.Block next = here.getRelative(face);
                if (next.isSolid() && arrow.getBoundingBox().expand(0.06).overlaps(next.getBoundingBox())) {
                    out.add(next);
                }
            }
            return out;
        }
        public boolean isShotFromCrossbow() {
            return ((AbstractArrow) c.api.get()).getWeapon() instanceof ItemStack w && w.getType() == Material.CROSSBOW;
        }
        public void setShooter(ProjectileSource source, boolean resetPickup) {
            AbstractArrow arrow = (AbstractArrow) c.api.get();
            var pickup = arrow.getPickupStatus();
            arrow.setShooter(source);
            if (!resetPickup) arrow.setPickupStatus(pickup);
        }
        public org.bukkit.Sound getHitSound() {
            return c.api.get() instanceof Trident ? org.bukkit.Sound.ITEM_TRIDENT_HIT_GROUND
                    : org.bukkit.Sound.ENTITY_ARROW_HIT;
        }
    }

    /** Стрела несёт один эффект: сервер хранит последний добавленный. */
    static final class ArrowEffectsFacet extends EffectsFacet {
        ArrowEffectsFacet(Ctx c) { super(c); }
        @Override public boolean addCustomEffect(PotionEffect effect, boolean override) {
            if (hasCustomEffect(effect.getType()) && !override) {
                return false;
            }
            store(List.of(effect));
            return true;
        }
    }

    static final class ItemFacet extends Facet {
        private static final int NO_AGE = -32768;
        ItemFacet(Ctx c) { super(c); }
        public UUID getThrower() { return nbt.uuid("Thrower"); }
        public void setThrower(UUID id) { nbt.write("Thrower", id == null ? "" : id.toString()); }
        public boolean canMobPickup() { return nbt.bool("cw.mob_pickup"); }
        public void setCanMobPickup(boolean v) { nbt.write("cw.mob_pickup", v); }
        public boolean isUnlimitedLifetime() { return nbt.i("Age") == NO_AGE; }
        public void setUnlimitedLifetime(boolean v) { nbt.write("Age", v ? NO_AGE : 0); }
        public boolean willAge() { return !isUnlimitedLifetime(); }
        public void setWillAge(boolean v) { nbt.write("Age", v ? 0 : NO_AGE); }
        /** Прочность лежащего предмета сервер не убавляет: любой урон его уничтожает. */
        public int getHealth() { return 5; }
        public void setHealth(int health) {
            if (health <= 0) c.api.get().remove();
        }
    }

    static final class CartFacet extends Facet {
        CartFacet(Ctx c) { super(c); }
        public double getMaxSpeed() {
            double max = nbt.has("cw.speed") ? nbt.d("cw.speed") : 0.4;
            return c.api.get().isInWater() ? max / 2 : max;
        }
        public void setMaxSpeed(double speed) {
            if (speed >= 0) nbt.write("cw.speed", speed);
        }
        public boolean isSlowWhenEmpty() { return nbt.bool("cw.slow_empty"); }
        public void setSlowWhenEmpty(boolean slow) { nbt.write("cw.slow_empty", slow); }
        public Vector getDerailedVelocityMod() { return vector(nbt.list("cw.derailed"), 0.5); }
        public void setDerailedVelocityMod(Vector v) { nbt.write("cw.derailed", list(v)); }
        public Vector getFlyingVelocityMod() { return vector(nbt.list("cw.flying"), 0.95); }
        public void setFlyingVelocityMod(Vector v) { nbt.write("cw.flying", list(v)); }
        public BlockData getDisplayBlockData() {
            if (nbt.read().get("cw.display") instanceof String s && !s.isEmpty()) {
                return Bukkit.createBlockData(s);
            }
            return Bukkit.createBlockData(switch (c.api.get().getType()) {
                case CHEST_MINECART -> "minecraft:chest[facing=north]";
                case FURNACE_MINECART -> "minecraft:furnace[facing=north]";
                case HOPPER_MINECART -> "minecraft:hopper";
                case TNT_MINECART -> "minecraft:tnt";
                case COMMAND_BLOCK_MINECART -> "minecraft:command_block";
                case SPAWNER_MINECART -> "minecraft:spawner";
                default -> "minecraft:air";
            });
        }
        public void setDisplayBlockData(BlockData data) {
            nbt.write("cw.display", data == null ? "" : data.getAsString());
        }
        public int getDisplayBlockOffset() { return nbt.i("cw.display_offset"); }
        public void setDisplayBlockOffset(int offset) { nbt.write("cw.display_offset", offset); }
    }

    /** Скорость и торможение лодки сервер берёт ванильные; {@code Boat.setMaxSpeed} их не меняет. */
    static final class BoatFacet extends Facet {
        BoatFacet(Ctx c) { super(c); }
        public Material getBoatMaterial() { return Material.matchMaterial(c.api.get().getType().getKey().toString()); }
        private String wood() {
            return c.api.get().getType().getKey().getKey().replaceAll("_(chest_)?(boat|raft)$", "");
        }
        public Boat.Type getBoatType() {
            try {
                return Boat.Type.valueOf(wood().toUpperCase(java.util.Locale.ROOT));
            } catch (IllegalArgumentException e) {
                // Породы новее перечисления: ваниль бросает то же самое.
                throw new EnumConstantNotPresentException(Boat.Type.class, wood());
            }
        }
        public void setBoatType(Boat.Type type) { fixed(); }
        public TreeSpecies getWoodType() {
            return switch (wood()) {
                case "spruce" -> TreeSpecies.REDWOOD;
                case "birch" -> TreeSpecies.BIRCH;
                case "jungle" -> TreeSpecies.JUNGLE;
                case "acacia" -> TreeSpecies.ACACIA;
                case "dark_oak" -> TreeSpecies.DARK_OAK;
                default -> TreeSpecies.GENERIC;
            };
        }
        public void setWoodType(TreeSpecies species) { fixed(); }
        private static void fixed() {
            throw new UnsupportedOperationException(
                    "Not supported - you must spawn a new entity to change boat type.");
        }
        public double getMaxSpeed() { return 0.4; }
        public double getOccupiedDeceleration() { return 0.2; }
        public double getUnoccupiedDeceleration() { return -1; }
        public boolean getWorkOnLand() { return false; }
        public Boat.Status getStatus() {
            Entity boat = c.api.get();
            if (!boat.isValid()) return Boat.Status.NOT_IN_WORLD;
            Location at = boat.getLocation();
            if (at.clone().add(0, boat.getHeight(), 0).getBlock().isLiquid()) return Boat.Status.UNDER_WATER;
            if (at.getBlock().isLiquid()) return Boat.Status.IN_WATER;
            return at.clone().subtract(0, 0.01, 0).getBlock().isSolid() ? Boat.Status.ON_LAND : Boat.Status.IN_AIR;
        }
    }

    static final class WolfFacet extends Facet {
        WolfFacet(Ctx c) { super(c); }
        public boolean isAngry() { return nbt.i("cw.anger_time") > 0; }
        /** {@code startPersistentAngerTimer}: 20–39 секунд. */
        public void setAngry(boolean angry) {
            nbt.write("cw.anger_time", angry ? ThreadLocalRandom.current().nextInt(400, 781) : 0);
            if (!angry) nbt.write("cw.target", "");
        }
        public boolean isWet() { return nbt.bool("cw.in_water"); }
        public boolean isInterested() { return false; }
        /** {@code Wolf.getTailAngle}. */
        public float getTailAngle() {
            if (isAngry()) return 1.5393804F;
            LivingEntity wolf = living();
            if (!((Tameable) wolf).isTamed()) return (float) (Math.PI / 5);
            float max = (float) nbt.d("cw.max_health");
            float lost = max <= 0 ? 0 : (max - (float) wolf.getHealth()) / max;
            return (0.55F - lost * 0.4F) * (float) Math.PI;
        }
    }

    static final class PigZombieFacet extends Facet {
        PigZombieFacet(Ctx c) { super(c); }
        public int getAnger() { return nbt.i("cw.anger_time"); }
        public void setAnger(int level) { nbt.write("cw.anger_time", Math.max(0, level)); }
        public boolean isAngry() { return getAnger() > 0; }
        public void setAngry(boolean angry) { setAnger(angry ? 400 : 0); }
        public boolean isConverting() { return false; }
        public int getConversionTime() {
            throw new UnsupportedOperationException("Not supported by this Entity.");
        }
        public void setConversionTime(int time) { getConversionTime(); }
    }

    static final class GuardianFacet extends Facet {
        GuardianFacet(Ctx c) { super(c); }
        public boolean isElder() { return c.api.get() instanceof ElderGuardian; }
        public void setElder(boolean elder) {
            throw new UnsupportedOperationException("Cannot change a guardian to an elder guardian");
        }
        public boolean hasLaser() { return nbt.i("cw.guardian_target_id") != 0; }
        public int getLaserDuration() { return isElder() ? 60 : 80; }
        public int getLaserTicks() { return nbt.i("cw.guardian_attack_time"); }
        public void setLaserTicks(int ticks) {
            if (ticks < -10) throw new IllegalArgumentException("ticks must be >= -10");
            nbt.write("cw.guardian_attack_time", ticks);
        }
        public boolean isMoving() { return living().getVelocity().lengthSquared() > 1.0e-4; }
    }

    static final class SteerableFacet extends Facet {
        SteerableFacet(Ctx c) { super(c); }
        public boolean hasSaddle() { return item() != null; }
        private ItemStack item() {
            var gear = living().getEquipment();
            ItemStack saddle = gear == null ? null : gear.getItem(EquipmentSlot.SADDLE);
            return saddle == null || saddle.getType().isAir() ? null : saddle;
        }
        public void setSaddle(boolean saddled) {
            living().getEquipment().setItem(EquipmentSlot.SADDLE, saddled ? new ItemStack(Material.SADDLE) : null);
        }
        public Material getSteerMaterial() {
            return c.api.get() instanceof Strider ? Material.WARPED_FUNGUS_ON_A_STICK : Material.CARROT_ON_A_STICK;
        }
        public int getBoostTicks() { return nbt.i("cw.strider_boost"); }
        public void setBoostTicks(int ticks) {
            if (ticks < 0) throw new IllegalArgumentException("ticks must be >= 0");
            nbt.write("cw.strider_boost", ticks, "cw.strider_boost_time", 0);
        }
        public int getCurrentBoostTicks() { return nbt.i("cw.strider_boost_time"); }
        public void setCurrentBoostTicks(int ticks) { nbt.write("cw.strider_boost_time", ticks); }
    }

    static final class FrogFacet extends Facet {
        FrogFacet(Ctx c) { super(c); }
        public Entity getTongueTarget() {
            int id = nbt.i("cw.frog_tongue_target");
            return id == 0 ? null : resolve(c.world(), id);
        }
        public void setTongueTarget(Entity e) { nbt.write("cw.frog_tongue_target", e == null ? 0 : e.getEntityId()); }
    }

    static final class SunFacet extends Facet {
        SunFacet(Ctx c) { super(c); }
        public boolean shouldBurnInDay() { return nbt.bool("cw.should_burn_in_day"); }
        public void setShouldBurnInDay(boolean burn) { nbt.write("cw.should_burn_in_day", burn); }
    }

    static final class MobFacet extends Facet {
        MobFacet(Ctx c) { super(c); }
        /** {@code Mob.isSunBurnTick} без случайности. */
        public boolean isInDaylight() {
            LivingEntity mob = living();
            Location eye = mob.getEyeLocation();
            return mob.getWorld().isDayTime() && !mob.isInWaterOrRain() && !mob.isInPowderedSnow()
                    && eye.getBlock().getLightFromSky() >= 12
                    && eye.getWorld().getHighestBlockYAt(eye) < eye.getBlockY();
        }
        public boolean shouldDespawnInPeaceful() {
            return c.api.get() instanceof Enemy && !(c.api.get() instanceof Shulker)
                    && !(c.api.get() instanceof EnderDragon) && !(c.api.get() instanceof PiglinAbstract);
        }
        public TriState getDespawnInPeacefulOverride() { return TriState.NOT_SET; }
        public int getHeadRotationSpeed() { return 10; }
        public int getMaxHeadPitch() { return 40; }
        /** Таблица вида: {@code entities/<вид>}; своя у моба не хранится. */
        public org.bukkit.loot.LootTable getLootTable() {
            NamespacedKey key = c.api.get().getType().getKey();
            String path = "entities/" + key.getKey();
            if (c.api.get() instanceof Sheep sheep && !sheep.isSheared()) {
                path += "/" + sheep.getColor().name().toLowerCase(java.util.Locale.ROOT);
            }
            return Bukkit.getLootTable(new NamespacedKey(key.getNamespace(), path));
        }
        public long getSeed() { return 0; }
    }

    /** Предмет в руке мобы не «используют» как игроки; движение — из контроллера. */
    static final class HandsFacet extends Facet {
        HandsFacet(Ctx c) { super(c); }
        public boolean hasActiveItem() { return false; }
        public ItemStack getActiveItem() { return ItemStack.empty(); }
        public ItemStack getItemInUse() { return null; }
        public int getItemInUseTicks() { return 0; }
        public int getActiveItemRemainingTime() { return 0; }
        public int getActiveItemUsedTime() { return 0; }
        public EquipmentSlot getActiveItemHand() { return EquipmentSlot.HAND; }
        public void clearActiveItem() {}
        public boolean isGliding() { return false; }
        public boolean isRiptiding() { return false; }
        public boolean isJumping() { return nbt.bool("cw.jump"); }
        public void setJumping(boolean jump) { nbt.write("cw.jump", jump); }
        public float getForwardsMovement() { return nbt.f("cw.zza"); }
        public float getSidewaysMovement() { return nbt.f("cw.xxa"); }
        public float getUpwardsMovement() { return nbt.f("cw.yya"); }
        /** {@code LivingEntity.getVoicePitch}. */
        public float getSoundPitch() {
            var random = ThreadLocalRandom.current();
            float base = living() instanceof Ageable a && !a.isAdult() ? 1.5F : 1;
            return (random.nextFloat() - random.nextFloat()) * 0.2F + base;
        }
        public double getAbsorptionAmount() { return 0; }
        public float getHurtDirection() { return 0; }
        public org.bukkit.entity.EntityCategory getCategory() {
            LivingEntity e = living();
            if (org.bukkit.Tag.ENTITY_TYPES_SENSITIVE_TO_SMITE.isTagged(e.getType())) return EntityCategory.UNDEAD;
            if (org.bukkit.Tag.ENTITY_TYPES_SENSITIVE_TO_BANE_OF_ARTHROPODS.isTagged(e.getType())) {
                return EntityCategory.ARTHROPOD;
            }
            if (org.bukkit.Tag.ENTITY_TYPES_SENSITIVE_TO_IMPALING.isTagged(e.getType())) return EntityCategory.WATER;
            return e instanceof Illager ? EntityCategory.ILLAGER : EntityCategory.NONE;
        }
    }

    static final class AnyFacet extends Facet {
        AnyFacet(Ctx c) { super(c); }
        public net.kyori.adventure.sound.Sound.Source soundSource() {
            Entity e = c.api.get();
            return e instanceof Enemy ? net.kyori.adventure.sound.Sound.Source.HOSTILE
                    : net.kyori.adventure.sound.Sound.Source.NEUTRAL;
        }
        public boolean isOnGround() { return nbt.bool("OnGround") || nbt.bool("cw.on_ground"); }
        public boolean isUnderWater() {
            Entity e = c.api.get();
            Location top = e.getLocation().add(0, e.getHeight() * 0.85, 0);
            return e.isInWater() && top.getBlock().getType() == Material.WATER;
        }
        public boolean isInPowderedSnow() {
            return EntityFacet.inFluid(c.api.get(), Material.POWDER_SNOW);
        }
        /** Свой счётчик есть у предмета, сферы и стрелы ({@code Age}, {@code life}). */
        public int getTicksLived() { return Math.max(1, nbt.has("Age") ? nbt.i("Age") : nbt.i("life")); }
        public void setTicksLived(int ticks) {
            if (ticks <= 0) throw new IllegalArgumentException("Age value (" + ticks + ") must be greater than 0");
            nbt.write(nbt.has("Age") ? "Age" : "life", ticks);
        }
        public float getFallDistance() { return nbt.f("fall_distance"); }
        /** {@code CraftEntity.spawnAt}: сущность API уже в мире. */
        public boolean spawnAt(Location at, org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason reason) {
            if (at == null || reason == null) throw new IllegalArgumentException("Location and reason cannot be null");
            return false;
        }
        public boolean isSneaking() { return c.api.get().getPose() == Pose.SNEAKING; }
        public ItemStack getWeapon() { return null; }
        public boolean isFreezeTickingLocked() { return false; }
        public TriState getFrictionState() { return TriState.NOT_SET; }
        public float getAirDrag() { return c.api.get() instanceof LivingEntity ? 0.91F : 0.98F; }
        /** Место появления Paper хранит в сохранении; здесь его нет. */
        public Location getOrigin() { return null; }
    }
}
