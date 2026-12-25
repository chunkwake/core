package dev.chunkwake.bridge;

import io.papermc.paper.registry.RegistryAccess;
import io.papermc.paper.registry.RegistryKey;
import java.util.List;
import java.util.UUID;
import org.bukkit.Bukkit;
import org.bukkit.DyeColor;
import org.bukkit.Keyed;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.Registry;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.*;
import org.bukkit.inventory.ItemStack;

/** Методы отдельных видов мобов (и жителя) поверх {@link EntityNbt}. */
final class SpeciesFacets {
    private SpeciesFacets() {}

    static void add(Class<?> cls, Facet.Ctx c, List<Object> out) {
        SpeciesExtras.add(cls, c, out);
        if (Villager.class.isAssignableFrom(cls)) out.add(new VillagerFacet(c));
        if (org.bukkit.entity.AbstractVillager.class.isAssignableFrom(cls)) out.add(new Trades.MerchantFacet(c));
        if (ZombieVillager.class.isAssignableFrom(cls)) out.add(new ZombieVillagerFacet(c));
        if (WanderingTrader.class.isAssignableFrom(cls)) out.add(new TraderFacet(c));
        if (Zombie.class.isAssignableFrom(cls)) out.add(new ZombieFacet(c));
        if (Skeleton.class.isAssignableFrom(cls)) out.add(new SkeletonFacet(c));
        if (Creeper.class.isAssignableFrom(cls)) out.add(new CreeperFacet(c));
        if (Enderman.class.isAssignableFrom(cls)) out.add(new EndermanFacet(c));
        if (Phantom.class.isAssignableFrom(cls)) out.add(new PhantomFacet(c));
        if (Shulker.class.isAssignableFrom(cls)) out.add(new ShulkerFacet(c));
        if (Wolf.class.isAssignableFrom(cls)) out.add(new WolfFacet(c));
        if (Cat.class.isAssignableFrom(cls)) out.add(new CatFacet(c));
        if (Parrot.class.isAssignableFrom(cls)) out.add(new ParrotFacet(c));
        if (Fox.class.isAssignableFrom(cls)) out.add(new FoxFacet(c));
        if (Panda.class.isAssignableFrom(cls)) out.add(new PandaFacet(c));
        if (Bee.class.isAssignableFrom(cls)) out.add(new BeeFacet(c));
        if (Goat.class.isAssignableFrom(cls)) out.add(new GoatFacet(c));
        if (Frog.class.isAssignableFrom(cls)) out.add(new FrogFacet(c));
        if (Allay.class.isAssignableFrom(cls)) out.add(new AllayFacet(c));
        if (Axolotl.class.isAssignableFrom(cls)) out.add(new AxolotlFacet(c));
        if (Cow.class.isAssignableFrom(cls)) out.add(new CowFacet(c));
        if (MushroomCow.class.isAssignableFrom(cls)) out.add(new MooshroomFacet(c));
        if (Pig.class.isAssignableFrom(cls)) out.add(new PigFacet(c));
        if (Chicken.class.isAssignableFrom(cls)) out.add(new ChickenFacet(c));
        if (Rabbit.class.isAssignableFrom(cls)) out.add(new RabbitFacet(c));
        if (Strider.class.isAssignableFrom(cls)) out.add(new StriderFacet(c));
        if (Horse.class.isAssignableFrom(cls)) out.add(new HorseFacet(c));
        if (Llama.class.isAssignableFrom(cls)) out.add(new LlamaFacet(c));
        if (ChestedHorse.class.isAssignableFrom(cls)) out.add(new ChestedFacet(c));
        if (SkeletonHorse.class.isAssignableFrom(cls)) out.add(new SkeletonHorseFacet(c));
        if (Camel.class.isAssignableFrom(cls)) out.add(new CamelFacet(c));
        if (AbstractHorse.class.isAssignableFrom(cls)) out.add(new AbstractHorseFacet(c));
        if (IronGolem.class.isAssignableFrom(cls)) out.add(new IronGolemFacet(c));
        if (Snowman.class.isAssignableFrom(cls)) out.add(new SnowmanFacet(c));
        if (Spellcaster.class.isAssignableFrom(cls)) out.add(new SpellFacet(c));
        if (Vex.class.isAssignableFrom(cls)) out.add(new VexFacet(c));
        if (Ravager.class.isAssignableFrom(cls)) out.add(new RavagerFacet(c));
        if (Vindicator.class.isAssignableFrom(cls)) out.add(new VindicatorFacet(c));
        if (Witch.class.isAssignableFrom(cls)) out.add(new WitchFacet(c));
        if (Raider.class.isAssignableFrom(cls)) out.add(new RaiderFacet(c));
        if (Turtle.class.isAssignableFrom(cls)) out.add(new TurtleFacet(c));
        if (TropicalFish.class.isAssignableFrom(cls)) out.add(new TropicalFishFacet(c));
        if (PufferFish.class.isAssignableFrom(cls)) out.add(new PufferFacet(c));
        if (Ghast.class.isAssignableFrom(cls)) out.add(new GhastFacet(c));
        if (EnderDragon.class.isAssignableFrom(cls)) out.add(new DragonFacet(c));
        if (Sniffer.class.isAssignableFrom(cls)) out.add(new SnifferFacet(c));
        if (Armadillo.class.isAssignableFrom(cls)) out.add(new ArmadilloFacet(c));
        if (Endermite.class.isAssignableFrom(cls)) out.add(new EndermiteFacet(c));
        if (Hoglin.class.isAssignableFrom(cls)) out.add(new HoglinFacet(c));
        if (PiglinAbstract.class.isAssignableFrom(cls)) out.add(new PiglinFacet(c));
        if (Mooshroom.matches(cls)) out.add(new ShearFacet(c));
        if (Tadpole.class.isAssignableFrom(cls)) out.add(new AgeFacet(c));
        if (Ageable.class.isAssignableFrom(cls)) out.add(new AgeFacet(c));
    }

    /** Виды, которые можно стричь. */
    private static final class Mooshroom {
        static boolean matches(Class<?> cls) {
            return Sheep.class.isAssignableFrom(cls) || MushroomCow.class.isAssignableFrom(cls)
                    || Snowman.class.isAssignableFrom(cls) || Bogged.class.isAssignableFrom(cls);
        }
    }

    static <T extends Keyed> T registry(RegistryKey<T> type, String name) {
        return registry(RegistryAccess.registryAccess().getRegistry(type), name);
    }

    static <T extends Keyed> T registry(Registry<T> registry, String name) {
        NamespacedKey key = name.isEmpty() ? null : NamespacedKey.fromString(name);
        return key == null ? null : registry.get(key);
    }

    static <E extends Enum<E>> E at(E[] values, int i) {
        return values[Math.clamp(i, 0, values.length - 1)];
    }

    static <T> T need(T value) {
        if (value == null) {
            throw new IllegalArgumentException("value cannot be null");
        }
        return value;
    }

    private static Location block(Facet f, int[] p) {
        return p.length == 3 ? new Location(f.c.world().api, p[0], p[1], p[2]) : null;
    }

    private static int[] ints(Location l) {
        return l == null ? new int[0] : new int[] {l.getBlockX(), l.getBlockY(), l.getBlockZ()};
    }

    private static OfflinePlayerRef player(UUID u) {
        return new OfflinePlayerRef(u);
    }

    private record OfflinePlayerRef(UUID id) {
        org.bukkit.OfflinePlayer get() {
            return id == null ? null : Bukkit.getOfflinePlayer(id);
        }
    }

    // --- общие группы ---

    /** {@code Ageable}/{@code Breedable}. */
    static final class AgeFacet extends Facet {
        AgeFacet(Ctx c) { super(c); }
        public boolean getAgeLock() { return nbt.bool("cw.age_locked"); }
        public void setAgeLock(boolean lock) { nbt.write("cw.age_locked", lock); }
        public void setBreed(boolean breed) {
            int age = nbt.i("cw.age");
            if (breed) {
                if (age >= 0) nbt.write("cw.age", 0);
            } else if (age >= 0) {
                nbt.write("cw.age", 6000);
            }
        }
    }

    static final class ShearFacet extends Facet {
        ShearFacet(Ctx c) { super(c); }
        public boolean readyToBeSheared() {
            if (!nbt.bool("cw.alive")) return false;
            if (living() instanceof Snowman) return nbt.bool("cw.has_pumpkin");
            if (living() instanceof MushroomCow) return nbt.i("cw.age") >= 0;
            return !nbt.bool("cw.sheared") && nbt.i("cw.age") >= 0;
        }
    }

    // --- жители и зомби ---

    /** Житель: {@code VillagerData}, опыт и пополнения из его NBT. */
    static final class VillagerFacet extends Facet {
        VillagerFacet(Ctx c) { super(c); }

        private String data(String key) {
            return nbt.compound("VillagerData").get(key) instanceof String s ? s : "";
        }

        private void data(String key, Object value) {
            var d = new java.util.LinkedHashMap<String, Object>(nbt.compound("VillagerData"));
            d.put(key, value);
            nbt.write("VillagerData", d);
        }

        public Villager.Profession getProfession() { return registry(Registry.VILLAGER_PROFESSION, data("profession")); }
        public void setProfession(Villager.Profession p) { data("profession", need(p).getKey().toString()); }
        public Villager.Type getVillagerType() { return registry(Registry.VILLAGER_TYPE, data("type")); }
        public void setVillagerType(Villager.Type t) { data("type", need(t).getKey().toString()); }
        public int getVillagerLevel() {
            return (int) EntityNbt.num(nbt.compound("VillagerData"), "level", 1);
        }
        public void setVillagerLevel(int level) {
            if (level < 1 || level > 5) {
                throw new IllegalArgumentException("level must be in range [1, 5]");
            }
            data("level", level);
        }
        public int getVillagerExperience() { return nbt.i("Xp"); }
        public void setVillagerExperience(int xp) {
            if (xp < 0) {
                throw new IllegalArgumentException("Experience must be positive");
            }
            nbt.write("Xp", xp);
        }
        public int getRestocksToday() { return nbt.i("RestocksToday"); }
        public void setRestocksToday(int n) { nbt.write("RestocksToday", n); }
        public int getRecipeCount() {
            return nbt.compound("Offers").get("Recipes") instanceof List<?> l ? l.size() : 0;
        }
        public boolean isTrading() { return false; }
        public double getHealth() { return nbt.d("Health"); }
        public double getMaxHealth() { return 20; }
        public void setHealth(double health) {
            if (health < 0 || health > 20) {
                throw new IllegalArgumentException("Health value (" + health + ") must be between 0 and 20");
            }
            nbt.write("Health", (float) health);
        }
    }

    static final class ZombieVillagerFacet extends Facet {
        ZombieVillagerFacet(Ctx c) { super(c); }
        public Villager.Profession getVillagerProfession() {
            return registry(Registry.VILLAGER_PROFESSION, nbt.s("cw.villager_profession"));
        }
        public void setVillagerProfession(Villager.Profession p) {
            nbt.write("cw.villager_profession", p == null ? "minecraft:none" : p.getKey().toString());
        }
        public Villager.Type getVillagerType() { return registry(Registry.VILLAGER_TYPE, nbt.s("cw.villager_kind")); }
        public void setVillagerType(Villager.Type t) { nbt.write("cw.villager_kind", need(t).getKey().toString()); }
        public boolean isConverting() { return nbt.i("cw.conversion_time") > 0; }
        public int getConversionTime() {
            if (!isConverting()) throw new IllegalStateException("Entity is not converting");
            return nbt.i("cw.conversion_time");
        }
        public void setConversionTime(int time) { nbt.write("cw.conversion_time", time < 0 ? 0 : time); }
        public org.bukkit.OfflinePlayer getConversionPlayer() { return player(nbt.uuid("cw.conversion_starter")).get(); }
        public void setConversionPlayer(org.bukkit.OfflinePlayer p) {
            nbt.write("cw.conversion_starter", p == null ? "" : p.getUniqueId().toString());
        }
    }

    static final class TraderFacet extends Facet {
        TraderFacet(Ctx c) { super(c); }
        public int getDespawnDelay() { return nbt.i("DespawnDelay"); }
        public void setDespawnDelay(int delay) { nbt.write("DespawnDelay", delay); }
    }

    static final class ZombieFacet extends Facet {
        ZombieFacet(Ctx c) { super(c); }
        public boolean isBaby() { return nbt.i("cw.age") < 0; }
        public boolean isAdult() { return !isBaby(); }
        public void setBaby(boolean baby) { nbt.write("cw.age", baby ? -24000 : 0); }
        public void setBaby() { setBaby(true); }
        public void setAdult() { setBaby(false); }
        public boolean canBreakDoors() { return nbt.bool("cw.can_break_doors"); }
        public void setCanBreakDoors(boolean value) { nbt.write("cw.can_break_doors", value); }
        /** Превращение в утопленника идёт, пока таймер не отрицательный. */
        public boolean isConverting() { return nbt.i("cw.husk_conversion_time") >= 0; }
        public int getConversionTime() {
            if (!isConverting()) throw new IllegalStateException("Entity not converting");
            return nbt.i("cw.husk_conversion_time");
        }
        public void setConversionTime(int time) { nbt.write("cw.husk_conversion_time", time < 0 ? -1 : time); }
        public boolean isDrowning() { return isConverting(); }
        public void startDrowning(int ticks) { setConversionTime(ticks); }
        public void stopDrowning() { setConversionTime(-1); }
    }

    static final class SkeletonFacet extends Facet {
        SkeletonFacet(Ctx c) { super(c); }
        public boolean isConverting() { return nbt.i("cw.husk_conversion_time") >= 0; }
        public int getConversionTime() {
            if (!isConverting()) throw new IllegalStateException("Entity is not converting");
            return nbt.i("cw.husk_conversion_time");
        }
        public void setConversionTime(int time) { nbt.write("cw.husk_conversion_time", time < 0 ? -1 : time); }
        public int inPowderedSnowTime() { return nbt.i("cw.husk_water_time"); }
    }

    // --- монстры ---

    static final class CreeperFacet extends Facet {
        CreeperFacet(Ctx c) { super(c); }
        public boolean isPowered() { return nbt.bool("cw.powered"); }
        public void setPowered(boolean powered) {
            var event = new org.bukkit.event.entity.CreeperPowerEvent((Creeper) living(),
                    powered ? org.bukkit.event.entity.CreeperPowerEvent.PowerCause.SET_ON
                            : org.bukkit.event.entity.CreeperPowerEvent.PowerCause.SET_OFF);
            Bukkit.getPluginManager().callEvent(event);
            if (!event.isCancelled()) nbt.write("cw.powered", powered);
        }
        public int getMaxFuseTicks() { return nbt.i("cw.max_swell"); }
        public void setMaxFuseTicks(int ticks) {
            if (ticks < 0) throw new IllegalArgumentException("ticks < 0");
            nbt.write("cw.max_swell", ticks);
        }
        public int getFuseTicks() { return nbt.i("cw.swell"); }
        public void setFuseTicks(int ticks) {
            if (ticks < 0 || ticks > getMaxFuseTicks()) {
                throw new IllegalArgumentException("Fuse ticks must be in [0, max]");
            }
            nbt.write("cw.swell", ticks);
        }
        public int getExplosionRadius() { return nbt.i("cw.explosion_radius"); }
        public void setExplosionRadius(int radius) {
            if (radius < 0) throw new IllegalArgumentException("radius < 0");
            nbt.write("cw.explosion_radius", radius);
        }
        public boolean isIgnited() { return nbt.bool("cw.ignited"); }
        public void setIgnited(boolean ignited) { nbt.write("cw.ignited", ignited); }
        public void ignite() { setIgnited(true); }
        public void ignite(Entity igniter) { ignite(); }
        /** Взрыв следующим тиком: фитиль доведён до конца. */
        public void explode() { nbt.write("cw.swell", Math.max(0, getMaxFuseTicks()), "cw.ignited", true); }
    }

    static final class EndermanFacet extends Facet {
        EndermanFacet(Ctx c) { super(c); }
        public BlockData getCarriedBlock() {
            String name = nbt.s("cw.carried");
            return name.isEmpty() ? null : Bukkit.createBlockData(name);
        }
        public void setCarriedBlock(BlockData data) {
            nbt.write("cw.carried", data == null ? "" : data.getMaterial().getKey().toString());
        }
    }

    static final class PhantomFacet extends Facet {
        PhantomFacet(Ctx c) { super(c); }
        public int getSize() { return nbt.i("cw.phantom_size"); }
        public void setSize(int size) { nbt.write("cw.phantom_size", Math.clamp(size, 0, 64)); }
        public Location getAnchorLocation() { return block(this, nbt.ints("cw.phantom_anchor")); }
        public void setAnchorLocation(Location l) { nbt.write("cw.phantom_anchor", ints(l)); }
        public UUID getSpawningEntity() { return nbt.uuid("cw.phantom_spawning_entity"); }
        public boolean shouldBurnInDay() { return nbt.bool("cw.should_burn_in_day"); }
        public void setShouldBurnInDay(boolean burn) { nbt.write("cw.should_burn_in_day", burn); }
    }

    static final class ShulkerFacet extends Facet {
        private static final BlockFace[] FACES = {
            BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST};

        ShulkerFacet(Ctx c) { super(c); }
        public float getPeek() { return nbt.i("cw.shulker_peek") / 100f; }
        public void setPeek(float peek) {
            if (peek < 0 || peek > 1) throw new IllegalArgumentException("value needs to be in between or equal to 0 and 1");
            nbt.write("cw.shulker_peek", (int) (peek * 100));
        }
        public BlockFace getAttachedFace() { return FACES[Math.clamp(nbt.i("cw.shulker_attach"), 0, 5)]; }
        public void setAttachedFace(BlockFace face) {
            for (int i = 0; i < FACES.length; i++) {
                if (FACES[i] == face) {
                    nbt.write("cw.shulker_attach", i);
                    return;
                }
            }
            throw new IllegalArgumentException("Face must be one of the six cardinal directions");
        }
        public DyeColor getColor() {
            int color = nbt.i("cw.shulker_color");
            return color >= 0 && color < 16 ? DyeColor.values()[color] : null;
        }
        public void setColor(DyeColor color) { nbt.write("cw.shulker_color", color == null ? 16 : color.ordinal()); }
    }

    static final class GhastFacet extends Facet {
        GhastFacet(Ctx c) { super(c); }
        public boolean isCharging() { return nbt.bool("cw.ghast_charging"); }
        public void setCharging(boolean charging) { nbt.write("cw.ghast_charging", charging); }
    }

    static final class DragonFacet extends Facet {
        DragonFacet(Ctx c) { super(c); }
        public EnderDragon.Phase getPhase() { return at(EnderDragon.Phase.values(), nbt.i("cw.dragon_phase")); }
        public void setPhase(EnderDragon.Phase phase) { nbt.write("cw.dragon_phase", need(phase).ordinal()); }
    }

    static final class EndermiteFacet extends Facet {
        EndermiteFacet(Ctx c) { super(c); }
        public int getLifetimeTicks() { return nbt.i("cw.endermite_life"); }
        public void setLifetimeTicks(int ticks) { nbt.write("cw.endermite_life", ticks); }
    }

    static final class HoglinFacet extends Facet {
        HoglinFacet(Ctx c) { super(c); }
        public boolean isImmuneToZombification() { return nbt.bool("cw.immune_to_zombification"); }
        public void setImmuneToZombification(boolean v) { nbt.write("cw.immune_to_zombification", v); }
        public boolean isAbleToBeHunted() { return !nbt.bool("cw.hoglin_cannot_be_hunted"); }
        public void setIsAbleToBeHunted(boolean v) { nbt.write("cw.hoglin_cannot_be_hunted", !v); }
        public int getConversionTime() { return nbt.i("cw.hoglin_overworld_time"); }
        public void setConversionTime(int time) { nbt.write("cw.hoglin_overworld_time", time); }
        public boolean isConverting() { return getConversionTime() > 0; }
    }

    static final class PiglinFacet extends Facet {
        PiglinFacet(Ctx c) { super(c); }
        public boolean isBaby() { return nbt.i("cw.age") < 0; }
        public void setBaby(boolean baby) { nbt.write("cw.age", baby ? -24000 : 0); }
        public boolean isImmuneToZombification() { return nbt.bool("cw.immune_to_zombification"); }
        public void setImmuneToZombification(boolean v) { nbt.write("cw.immune_to_zombification", v); }
        public boolean isAbleToHunt() { return !nbt.bool("cw.piglin_cannot_hunt"); }
        public void setIsAbleToHunt(boolean v) { nbt.write("cw.piglin_cannot_hunt", !v); }
        public int getConversionTime() { return nbt.i("cw.hoglin_overworld_time"); }
        public void setConversionTime(int time) { nbt.write("cw.hoglin_overworld_time", time); }
        public boolean isConverting() { return getConversionTime() > 0; }
    }

    // --- приручаемые и животные ---

    static final class WolfFacet extends Facet {
        WolfFacet(Ctx c) { super(c); }
        public DyeColor getCollarColor() { return at(DyeColor.values(), nbt.i("cw.wolf_collar")); }
        public void setCollarColor(DyeColor color) { nbt.write("cw.wolf_collar", need(color).ordinal()); }
        public Wolf.Variant getVariant() { return registry(RegistryKey.WOLF_VARIANT, nbt.s("variant")); }
        public void setVariant(Wolf.Variant v) { nbt.write("variant", need(v).getKey().toString()); }
        public Wolf.SoundVariant getSoundVariant() { return registry(RegistryKey.WOLF_SOUND_VARIANT, nbt.s("sound_variant")); }
        public void setSoundVariant(Wolf.SoundVariant v) { nbt.write("sound_variant", need(v).getKey().toString()); }
    }

    static final class CatFacet extends Facet {
        CatFacet(Ctx c) { super(c); }
        public DyeColor getCollarColor() { return at(DyeColor.values(), nbt.i("cw.cat_collar")); }
        public void setCollarColor(DyeColor color) { nbt.write("cw.cat_collar", need(color).ordinal()); }
        public Cat.Type getCatType() { return registry(RegistryKey.CAT_VARIANT, nbt.s("variant")); }
        public void setCatType(Cat.Type type) { nbt.write("variant", need(type).getKey().toString()); }
        public Cat.SoundVariant getSoundVariant() { return registry(RegistryKey.CAT_SOUND_VARIANT, nbt.s("sound_variant")); }
        public void setSoundVariant(Cat.SoundVariant v) { nbt.write("sound_variant", need(v).getKey().toString()); }
        public boolean isLyingDown() { return nbt.bool("cw.cat_lying"); }
        public void setLyingDown(boolean v) { nbt.write("cw.cat_lying", v); }
        public boolean isHeadUp() { return nbt.bool("cw.cat_relaxed"); }
        public void setHeadUp(boolean v) { nbt.write("cw.cat_relaxed", v); }
    }

    static final class ParrotFacet extends Facet {
        ParrotFacet(Ctx c) { super(c); }
        public Parrot.Variant getVariant() { return at(Parrot.Variant.values(), nbt.i("cw.parrot_variant")); }
        public void setVariant(Parrot.Variant v) { nbt.write("cw.parrot_variant", need(v).ordinal()); }
    }

    static final class CowFacet extends Facet {
        CowFacet(Ctx c) { super(c); }
        public Cow.Variant getVariant() { return registry(RegistryKey.COW_VARIANT, nbt.s("variant")); }
        public void setVariant(Cow.Variant v) { nbt.write("variant", need(v).getKey().toString()); }
        public Cow.SoundVariant getSoundVariant() { return registry(RegistryKey.COW_SOUND_VARIANT, nbt.s("sound_variant")); }
        public void setSoundVariant(Cow.SoundVariant v) { nbt.write("sound_variant", need(v).getKey().toString()); }
    }

    static final class MooshroomFacet extends Facet {
        MooshroomFacet(Ctx c) { super(c); }
        public MushroomCow.Variant getVariant() {
            return nbt.bool("cw.mooshroom_brown") ? MushroomCow.Variant.BROWN : MushroomCow.Variant.RED;
        }
        public void setVariant(MushroomCow.Variant v) {
            nbt.write("cw.mooshroom_brown", need(v) == MushroomCow.Variant.BROWN);
        }
    }

    static final class PigFacet extends Facet {
        PigFacet(Ctx c) { super(c); }
        public Pig.Variant getVariant() { return registry(RegistryKey.PIG_VARIANT, nbt.s("variant")); }
        public void setVariant(Pig.Variant v) { nbt.write("variant", need(v).getKey().toString()); }
        public Pig.SoundVariant getSoundVariant() { return registry(RegistryKey.PIG_SOUND_VARIANT, nbt.s("sound_variant")); }
        public void setSoundVariant(Pig.SoundVariant v) { nbt.write("sound_variant", need(v).getKey().toString()); }
    }

    static final class ChickenFacet extends Facet {
        ChickenFacet(Ctx c) { super(c); }
        public Chicken.Variant getVariant() { return registry(RegistryKey.CHICKEN_VARIANT, nbt.s("variant")); }
        public void setVariant(Chicken.Variant v) { nbt.write("variant", need(v).getKey().toString()); }
        public Chicken.SoundVariant getSoundVariant() {
            return registry(RegistryKey.CHICKEN_SOUND_VARIANT, nbt.s("sound_variant"));
        }
        public void setSoundVariant(Chicken.SoundVariant v) { nbt.write("sound_variant", need(v).getKey().toString()); }
        public boolean isChickenJockey() { return nbt.bool("cw.chicken_jockey"); }
        public void setIsChickenJockey(boolean v) { nbt.write("cw.chicken_jockey", v); }
        public int getEggLayTime() { return nbt.i("cw.egg_time"); }
        public void setEggLayTime(int time) { nbt.write("cw.egg_time", time); }
    }

    static final class RabbitFacet extends Facet {
        RabbitFacet(Ctx c) { super(c); }
        public int getMoreCarrotTicks() { return nbt.i("cw.more_carrot_ticks"); }
        public void setMoreCarrotTicks(int ticks) { nbt.write("cw.more_carrot_ticks", ticks); }
    }

    static final class StriderFacet extends Facet {
        StriderFacet(Ctx c) { super(c); }
        public boolean isShivering() { return nbt.bool("cw.strider_suffocating"); }
        public int getBoostTicks() { return nbt.i("cw.strider_boost"); }
        public void setBoostTicks(int ticks) {
            if (ticks < 0) throw new IllegalArgumentException("ticks must be >= 0");
            nbt.write("cw.strider_boost", ticks, "cw.strider_boost_time", 0);
        }
        public int getCurrentBoostTicks() { return nbt.i("cw.strider_boost_time"); }
        public void setCurrentBoostTicks(int ticks) { nbt.write("cw.strider_boost_time", ticks); }
    }

    static final class AbstractHorseFacet extends Facet {
        AbstractHorseFacet(Ctx c) { super(c); }
        public int getDomestication() { return nbt.i("cw.horse_temper"); }
        public void setDomestication(int v) {
            if (v < 0 || v > 100) throw new IllegalArgumentException("Domestication must be between 0 and 100");
            nbt.write("cw.horse_temper", v);
        }
        public int getMaxDomestication() { return 100; }
        public double getJumpStrength() { return nbt.d("cw.horse_jump"); }
        public void setJumpStrength(double v) {
            if (v < 0) throw new IllegalArgumentException("Jump strength cannot be less than 0");
            nbt.write("cw.horse_jump", v);
        }
        public boolean isEating() { return nbt.bool("cw.horse_eating"); }
        public boolean isEatingGrass() { return isEating(); }
        public boolean isEatingHaystack() { return isEating(); }
        public void setEating(boolean v) { nbt.write("cw.horse_eating", v); }
        public void setEatingGrass(boolean v) { setEating(v); }
        public void setEatingHaystack(boolean v) { setEating(v); }
        public boolean isRearing() { return nbt.bool("cw.horse_standing"); }
        public void setRearing(boolean v) { nbt.write("cw.horse_standing", v); }
    }

    static final class HorseFacet extends Facet {
        HorseFacet(Ctx c) { super(c); }
        public Horse.Color getColor() { return at(Horse.Color.values(), nbt.i("cw.horse_variant")); }
        public void setColor(Horse.Color color) { nbt.write("cw.horse_variant", need(color).ordinal()); }
        public Horse.Style getStyle() { return at(Horse.Style.values(), nbt.i("cw.horse_markings")); }
        public void setStyle(Horse.Style style) { nbt.write("cw.horse_markings", need(style).ordinal()); }
    }

    static final class LlamaFacet extends Facet {
        LlamaFacet(Ctx c) { super(c); }
        public Llama.Color getColor() { return at(Llama.Color.values(), nbt.i("cw.llama_variant")); }
        public void setColor(Llama.Color color) { nbt.write("cw.llama_variant", need(color).ordinal()); }
        public int getStrength() { return nbt.i("cw.llama_strength"); }
        public void setStrength(int strength) {
            if (strength < 1 || strength > 5) throw new IllegalArgumentException("Strength must be between 1 and 5");
            nbt.write("cw.llama_strength", strength);
        }
    }

    static final class ChestedFacet extends Facet {
        ChestedFacet(Ctx c) { super(c); }
        public boolean isCarryingChest() { return nbt.bool("cw.chested"); }
        public void setCarryingChest(boolean chest) { nbt.write("cw.chested", chest); }
    }

    static final class SkeletonHorseFacet extends Facet {
        SkeletonHorseFacet(Ctx c) { super(c); }
        public boolean isTrapped() { return nbt.bool("cw.skeleton_trap"); }
        public void setTrapped(boolean v) { nbt.write("cw.skeleton_trap", v); }
        public int getTrapTime() { return nbt.i("cw.skeleton_trap_time"); }
        public void setTrapTime(int time) { nbt.write("cw.skeleton_trap_time", time); }
    }

    static final class CamelFacet extends Facet {
        CamelFacet(Ctx c) { super(c); }
        public boolean isDashing() { return nbt.bool("cw.camel_dash"); }
        public void setDashing(boolean v) { nbt.write("cw.camel_dash", v); }
    }

    static final class FoxFacet extends Facet {
        FoxFacet(Ctx c) { super(c); }
        private boolean flag(int bit) { return (nbt.i("cw.fox_flags") & bit) != 0; }
        private void flag(int bit, boolean on) {
            int f = nbt.i("cw.fox_flags");
            nbt.write("cw.fox_flags", on ? f | bit : f & ~bit);
        }
        public Fox.Type getFoxType() { return at(Fox.Type.values(), nbt.i("cw.fox_variant")); }
        public void setFoxType(Fox.Type type) { nbt.write("cw.fox_variant", need(type).ordinal()); }
        public boolean isSitting() { return flag(1); }
        public void setSitting(boolean v) { flag(1, v); }
        public boolean isCrouching() { return flag(2); }
        public void setCrouching(boolean v) { flag(2, v); }
        public boolean isInterested() { return flag(4); }
        public void setInterested(boolean v) { flag(4, v); }
        public boolean isLeaping() { return flag(8); }
        public void setLeaping(boolean v) { flag(8, v); }
        public boolean isSleeping() { return flag(16); }
        public void setSleeping(boolean v) { flag(16, v); }
        public boolean isFaceplanted() { return flag(32); }
        public void setFaceplanted(boolean v) { flag(32, v); }
        public boolean isDefending() { return flag(64); }
        public void setDefending(boolean v) { flag(64, v); }
        private AnimalTamer trusted(int i) {
            UUID u = nbt.uuid("cw.fox_trusted" + i);
            return u == null ? null : Bukkit.getOfflinePlayer(u);
        }
        public AnimalTamer getFirstTrustedPlayer() { return trusted(0); }
        public AnimalTamer getSecondTrustedPlayer() { return trusted(1); }
        public void setFirstTrustedPlayer(AnimalTamer p) {
            if (p == null && trusted(1) != null) {
                throw new IllegalStateException("Must remove second trusted player first");
            }
            nbt.write("cw.fox_trusted0", p == null ? "" : p.getUniqueId().toString());
        }
        public void setSecondTrustedPlayer(AnimalTamer p) {
            if (p != null && trusted(0) == null) {
                throw new IllegalStateException("Must add first trusted player first");
            }
            nbt.write("cw.fox_trusted1", p == null ? "" : p.getUniqueId().toString());
        }
    }

    static final class PandaFacet extends Facet {
        PandaFacet(Ctx c) { super(c); }
        private boolean flag(int bit) { return (nbt.i("cw.panda_flags") & bit) != 0; }
        private void flag(int bit, boolean on) {
            int f = nbt.i("cw.panda_flags");
            nbt.write("cw.panda_flags", on ? f | bit : f & ~bit);
        }
        public Panda.Gene getMainGene() { return at(Panda.Gene.values(), nbt.i("cw.panda_main_gene")); }
        public void setMainGene(Panda.Gene g) { nbt.write("cw.panda_main_gene", need(g).ordinal()); }
        public Panda.Gene getHiddenGene() { return at(Panda.Gene.values(), nbt.i("cw.panda_hidden_gene")); }
        public void setHiddenGene(Panda.Gene g) { nbt.write("cw.panda_hidden_gene", need(g).ordinal()); }
        /** {@code Panda.getVariant}: рецессивный ген виден только парой. */
        public Panda.Gene getCombinedGene() {
            Panda.Gene main = getMainGene();
            if (main.isRecessive()) {
                return main == getHiddenGene() ? main : Panda.Gene.NORMAL;
            }
            return main;
        }
        public boolean isSneezing() { return flag(2); }
        public void setSneezing(boolean v) { flag(2, v); }
        public boolean isRolling() { return flag(4); }
        public void setRolling(boolean v) { flag(4, v); }
        public boolean isSitting() { return flag(8); }
        public void setSitting(boolean v) { flag(8, v); }
        public boolean isOnBack() { return flag(16); }
        public void setOnBack(boolean v) { flag(16, v); }
        public int getUnhappyTicks() { return nbt.i("cw.panda_unhappy"); }
        public void setUnhappyTicks(int t) { nbt.write("cw.panda_unhappy", t); }
        public int getSneezeTicks() { return nbt.i("cw.panda_sneeze"); }
        public void setSneezeTicks(int t) { nbt.write("cw.panda_sneeze", t); }
        public int getEatingTicks() { return nbt.i("cw.panda_eat"); }
        public void setEatingTicks(int t) { nbt.write("cw.panda_eat", t); }
        public boolean isEating() { return getEatingTicks() > 0; }
        public void setEating(boolean v) { setEatingTicks(v ? 1 : 0); }
    }

    static final class BeeFacet extends Facet {
        BeeFacet(Ctx c) { super(c); }
        public boolean hasNectar() { return nbt.bool("cw.has_nectar"); }
        public void setHasNectar(boolean v) { nbt.write("cw.has_nectar", v); }
        public boolean hasStung() { return nbt.bool("cw.has_stung"); }
        public void setHasStung(boolean v) { nbt.write("cw.has_stung", v); }
        public int getAnger() { return nbt.i("cw.anger_time"); }
        public void setAnger(int anger) { nbt.write("cw.anger_time", Math.max(0, anger)); }
        public Location getHive() { return block(this, nbt.ints("cw.hive_pos")); }
        public void setHive(Location l) { nbt.write("cw.hive_pos", ints(l)); }
        public Location getFlower() { return block(this, nbt.ints("cw.flower_target")); }
        public void setFlower(Location l) { nbt.write("cw.flower_target", ints(l)); }
        public int getTimeSinceSting() { return nbt.i("cw.time_since_sting"); }
        public void setTimeSinceSting(int t) { nbt.write("cw.time_since_sting", t); }
        public int getCropsGrownSincePollination() { return nbt.i("cw.crops_grown"); }
        public void setCropsGrownSincePollination(int n) { nbt.write("cw.crops_grown", Math.clamp(n, 0, 10)); }
    }

    static final class GoatFacet extends Facet {
        GoatFacet(Ctx c) { super(c); }
        public boolean isScreaming() { return nbt.bool("cw.goat_screaming"); }
        public void setScreaming(boolean v) { nbt.write("cw.goat_screaming", v); }
        public boolean hasLeftHorn() { return nbt.bool("cw.goat_left_horn"); }
        public void setLeftHorn(boolean v) { nbt.write("cw.goat_left_horn", v); }
        public boolean hasRightHorn() { return nbt.bool("cw.goat_right_horn"); }
        public void setRightHorn(boolean v) { nbt.write("cw.goat_right_horn", v); }
    }

    static final class FrogFacet extends Facet {
        private static final String[] IDS = {"temperate", "warm", "cold"};

        FrogFacet(Ctx c) { super(c); }
        public Frog.Variant getVariant() {
            return registry(RegistryKey.FROG_VARIANT, "minecraft:" + IDS[Math.clamp(nbt.i("cw.frog_variant"), 0, 2)]);
        }
        public void setVariant(Frog.Variant v) {
            int i = java.util.Arrays.asList(IDS).indexOf(need(v).getKey().getKey());
            if (i >= 0) nbt.write("cw.frog_variant", i);
        }
    }

    static final class AllayFacet extends Facet {
        AllayFacet(Ctx c) { super(c); }
        public boolean canDuplicate() { return nbt.bool("cw.allay_can_duplicate"); }
        public void setCanDuplicate(boolean v) { nbt.write("cw.allay_can_duplicate", v); }
        public long getDuplicationCooldown() { return nbt.l("cw.allay_duplication_cooldown"); }
        public void setDuplicationCooldown(long ticks) { nbt.write("cw.allay_duplication_cooldown", ticks); }
        public void resetDuplicationCooldown() { setDuplicationCooldown(6000); }
        public boolean isDancing() { return nbt.bool("cw.allay_dancing"); }
        public void startDancing() { nbt.write("cw.allay_dancing", true); }
        public void stopDancing() { nbt.write("cw.allay_dancing", false); }
    }

    static final class AxolotlFacet extends Facet {
        AxolotlFacet(Ctx c) { super(c); }
        public boolean isPlayingDead() { return nbt.i("cw.axolotl_play_dead") > 0; }
        public void setPlayingDead(boolean v) { nbt.write("cw.axolotl_play_dead", v ? 200 : 0); }
    }

    static final class SnifferFacet extends Facet {
        SnifferFacet(Ctx c) { super(c); }
        public Sniffer.State getState() { return at(Sniffer.State.values(), nbt.i("cw.sniffer_state")); }
        public void setState(Sniffer.State s) { nbt.write("cw.sniffer_state", need(s).ordinal()); }
    }

    static final class ArmadilloFacet extends Facet {
        ArmadilloFacet(Ctx c) { super(c); }
        public Armadillo.State getState() { return at(Armadillo.State.values(), nbt.i("cw.armadillo_state")); }
        public void rollUp() { nbt.write("cw.armadillo_state", 1); }
        public void rollOut() { nbt.write("cw.armadillo_state", 3); }
    }

    // --- големы, разбойники, вода ---

    static final class IronGolemFacet extends Facet {
        IronGolemFacet(Ctx c) { super(c); }
        public boolean isPlayerCreated() { return nbt.bool("cw.player_created"); }
        public void setPlayerCreated(boolean v) { nbt.write("cw.player_created", v); }
    }

    static final class SnowmanFacet extends Facet {
        SnowmanFacet(Ctx c) { super(c); }
        public boolean isDerp() { return !nbt.bool("cw.has_pumpkin"); }
        public void setDerp(boolean derp) { nbt.write("cw.has_pumpkin", !derp); }
    }

    static final class SpellFacet extends Facet {
        SpellFacet(Ctx c) { super(c); }
        public Spellcaster.Spell getSpell() { return at(Spellcaster.Spell.values(), nbt.i("cw.evoker_spell")); }
        public void setSpell(Spellcaster.Spell spell) { nbt.write("cw.evoker_spell", need(spell).ordinal()); }
    }

    static final class VexFacet extends Facet {
        VexFacet(Ctx c) { super(c); }
        public boolean hasLimitedLifetime() { return nbt.i("cw.limited_life") > 0; }
        public int getLimitedLifetimeTicks() { return nbt.i("cw.limited_life"); }
        public void setLimitedLifetimeTicks(int ticks) { nbt.write("cw.limited_life", ticks); }
        public void setLimitedLifetime(boolean limited) {
            if (!limited) nbt.write("cw.limited_life", 0);
            else if (!hasLimitedLifetime()) nbt.write("cw.limited_life", 600);
        }
        public boolean isCharging() { return nbt.bool("cw.aggressive"); }
        public void setCharging(boolean v) { nbt.write("cw.aggressive", v); }
    }

    static final class RavagerFacet extends Facet {
        RavagerFacet(Ctx c) { super(c); }
        public int getAttackTicks() { return nbt.i("cw.ravager_attack_tick"); }
        public void setAttackTicks(int t) { nbt.write("cw.ravager_attack_tick", t); }
        public int getStunnedTicks() { return nbt.i("cw.ravager_stun_tick"); }
        public void setStunnedTicks(int t) { nbt.write("cw.ravager_stun_tick", t); }
        public int getRoarTicks() { return nbt.i("cw.ravager_roar_tick"); }
        public void setRoarTicks(int t) { nbt.write("cw.ravager_roar_tick", t); }
    }

    static final class VindicatorFacet extends Facet {
        VindicatorFacet(Ctx c) { super(c); }
        public boolean isJohnny() { return nbt.bool("cw.vindicator_johnny"); }
        public void setJohnny(boolean v) { nbt.write("cw.vindicator_johnny", v); }
    }

    static final class WitchFacet extends Facet {
        WitchFacet(Ctx c) { super(c); }
        public boolean isDrinkingPotion() { return nbt.i("cw.witch_drink_time") > 0; }
        public int getPotionUseTimeLeft() { return nbt.i("cw.witch_drink_time"); }
        public void setPotionUseTimeLeft(int t) { nbt.write("cw.witch_drink_time", t); }
    }

    static final class RaiderFacet extends Facet {
        RaiderFacet(Ctx c) { super(c); }
        public boolean isPatrolLeader() { return nbt.bool("cw.patrol_leader"); }
        public void setPatrolLeader(boolean v) { nbt.write("cw.patrol_leader", v); }
        public org.bukkit.Raid getRaid() {
            return c.world().getRaids().stream()
                    .filter(r -> r.getRaiders().stream().anyMatch(x -> x.getUniqueId().equals(living().getUniqueId())))
                    .findFirst().orElse(null);
        }
        public boolean isCanJoinRaid() { return nbt.bool("cw.raider_can_join"); }
        public void setCanJoinRaid(boolean v) { nbt.write("cw.raider_can_join", v); }
        public int getWave() { return nbt.i("cw.raider_wave"); }
        public void setWave(int wave) {
            if (wave < 0) throw new IllegalArgumentException("wave must be >= 0");
            nbt.write("cw.raider_wave", wave);
        }
        public boolean isCelebrating() { return nbt.bool("cw.raider_celebrating"); }
        public void setCelebrating(boolean v) { nbt.write("cw.raider_celebrating", v); }
        public Block getPatrolTarget() {
            Location l = block(this, nbt.ints("cw.patrol_target"));
            return l == null ? null : l.getBlock();
        }
        public void setPatrolTarget(Block b) {
            nbt.write("cw.patrol_target", b == null ? new int[0] : ints(b.getLocation()), "cw.patrolling", b != null);
        }
    }

    static final class TurtleFacet extends Facet {
        TurtleFacet(Ctx c) { super(c); }
        public boolean hasEgg() { return nbt.bool("cw.turtle_has_egg"); }
        public void setHasEgg(boolean v) { nbt.write("cw.turtle_has_egg", v); }
        public boolean isLayingEgg() { return nbt.bool("cw.turtle_laying"); }
        public Location getHome() { return block(this, nbt.ints("cw.turtle_home")); }
        public void setHome(Location l) { nbt.write("cw.turtle_home", ints(need(l))); }
    }

    static final class PufferFacet extends Facet {
        PufferFacet(Ctx c) { super(c); }
        public int getPuffState() { return nbt.i("cw.puff_state"); }
        public void setPuffState(int state) { nbt.write("cw.puff_state", Math.clamp(state, 0, 2)); }
    }

    /** Вариант — {@code TropicalFish.getPackedVariant}: узор, цвет тела, цвет узора. */
    static final class TropicalFishFacet extends Facet {
        TropicalFishFacet(Ctx c) { super(c); }

        static int patternId(TropicalFish.Pattern p) {
            return p.ordinal() / 6 | (p.ordinal() % 6) << 8;
        }

        private int variant() { return nbt.i("cw.tropical_variant"); }
        private void write(int pattern, int body, int color) {
            nbt.write("cw.tropical_variant", pattern & 0xffff | (body & 0xff) << 16 | (color & 0xff) << 24);
        }

        public TropicalFish.Pattern getPattern() {
            int id = variant() & 0xffff;
            return at(TropicalFish.Pattern.values(), (id & 0xff) * 6 + (id >> 8));
        }
        public DyeColor getBodyColor() { return at(DyeColor.values(), variant() >> 16 & 0xff); }
        public DyeColor getPatternColor() { return at(DyeColor.values(), variant() >>> 24); }
        public void setPattern(TropicalFish.Pattern p) {
            write(patternId(need(p)), variant() >> 16, variant() >>> 24);
        }
        public void setBodyColor(DyeColor color) { write(variant(), need(color).ordinal(), variant() >>> 24); }
        public void setPatternColor(DyeColor color) { write(variant(), variant() >> 16, need(color).ordinal()); }
    }
}
