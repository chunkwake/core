package dev.chunkwake.bridge;

import com.destroystokyo.paper.entity.villager.Reputation;
import com.destroystokyo.paper.entity.villager.ReputationType;
import io.papermc.paper.potion.SuspiciousEffectEntry;
import io.papermc.paper.world.WeatheringCopperState;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.entity.*;
import org.bukkit.entity.memory.MemoryKey;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.MerchantRecipe;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** Вторая часть видовых методов: память, злость, репутация и прочее по NBT моба. */
final class SpeciesExtras {
    private SpeciesExtras() {}

    static void add(Class<?> cls, Facet.Ctx c, List<Object> out) {
        if (Villager.class.isAssignableFrom(cls)) out.add(new Townsfolk(c));
        if (WanderingTrader.class.isAssignableFrom(cls)) out.add(new Wanderer(c));
        if (Warden.class.isAssignableFrom(cls)) out.add(new WardenFacet(c));
        if (Bat.class.isAssignableFrom(cls)) out.add(new BatFacet(c));
        if (CopperGolem.class.isAssignableFrom(cls)) out.add(new CopperFacet(c));
        if (Sniffer.class.isAssignableFrom(cls)) out.add(new ExploredFacet(c));
        if (Guardian.class.isAssignableFrom(cls)) out.add(new LaserFacet(c));
        if (Llama.class.isAssignableFrom(cls)) out.add(new CaravanFacet(c));
        if (Panda.class.isAssignableFrom(cls)) out.add(new ScaredFacet(c));
        if (Ocelot.class.isAssignableFrom(cls)) out.add(new OcelotFacet(c));
        if (PolarBear.class.isAssignableFrom(cls)) out.add(new PolarFacet(c));
        if (Zoglin.class.isAssignableFrom(cls)) out.add(new ZoglinFacet(c));
        if (Zombie.class.isAssignableFrom(cls)) out.add(new ZombieLegacy(c));
        if (AbstractSkeleton.class.isAssignableFrom(cls)) out.add(new SkeletonLegacy(c));
        if (Endermite.class.isAssignableFrom(cls)) out.add(new EndermiteLegacy(c));
        if (Enderman.class.isAssignableFrom(cls)) out.add(new CarriedLegacy(c));
        if (Strider.class.isAssignableFrom(cls)) out.add(new ShiverFacet(c));
        if (Creaking.class.isAssignableFrom(cls)) out.add(new CreakingFacet(c));
        if (Vex.class.isAssignableFrom(cls)) out.add(new LifeFacet(c));
        if (EnderDragon.class.isAssignableFrom(cls)) out.add(new DyingDragon(c));
        if (Allay.class.isAssignableFrom(cls)) out.add(new DuplicateFacet(c));
        if (Piglin.class.isAssignableFrom(cls)) out.add(new DanceFacet(c));
        if (MushroomCow.class.isAssignableFrom(cls)) out.add(new StewFacet(c));
        if (Animals.class.isAssignableFrom(cls)) out.add(new FoodFacet(c));
        if (Wither.class.isAssignableFrom(cls)) out.add(new InvulFacet(c));
        if (EnderCrystal.class.isAssignableFrom(cls)) out.add(new CrystalFacet(c));
        if (AbstractHorse.class.isAssignableFrom(cls) || AbstractNautilus.class.isAssignableFrom(cls)
                || AbstractVillager.class.isAssignableFrom(cls)) {
            out.add(new EntityInventory.Holder(c, cls));
        }
        if (io.papermc.paper.entity.Bucketable.class.isAssignableFrom(cls)) out.add(new BucketFacet(c));
        if (Raider.class.isAssignableFrom(cls)) out.add(new CheerFacet(c));
    }

    // --- жители ---

    static final class Townsfolk extends Facet {
        private static final Map<MemoryKey<?>, String> PLACES = Map.of(
                MemoryKey.HOME, "cw.mem.home",
                MemoryKey.JOB_SITE, "cw.mem.job_site",
                MemoryKey.POTENTIAL_JOB_SITE, "cw.mem.potential_job_site",
                MemoryKey.MEETING_POINT, "cw.mem.meeting_point",
                MemoryKey.HIDING_PLACE, "cw.mem.hiding_place");
        private static final Map<MemoryKey<?>, String> TIMES = Map.of(
                MemoryKey.LAST_SLEPT, "cw.mem.last_slept",
                MemoryKey.LAST_WOKEN, "cw.mem.last_woken",
                MemoryKey.LAST_WORKED_AT_POI, "cw.mem.last_worked_at_poi");

        Townsfolk(Ctx c) { super(c); }

        @SuppressWarnings("unchecked")
        public <T> T getMemory(MemoryKey<T> key) {
            if (key == null) throw new IllegalArgumentException("memoryKey cannot be null");
            if (PLACES.containsKey(key)) {
                int[] p = nbt.ints(PLACES.get(key));
                return p.length == 3 ? (T) new Location(c.world().api, p[0], p[1], p[2]) : null;
            }
            if (TIMES.containsKey(key)) {
                return nbt.has(TIMES.get(key)) ? (T) Long.valueOf(nbt.l(TIMES.get(key))) : null;
            }
            return (T) PluginState.memory(living().getUniqueId(), key);
        }

        public <T> void setMemory(MemoryKey<T> key, T value) {
            if (key == null) throw new IllegalArgumentException("memoryKey cannot be null");
            if (PLACES.containsKey(key)) {
                Location l = (Location) value;
                nbt.write(PLACES.get(key), l == null ? new int[0]
                        : new int[] {l.getBlockX(), l.getBlockY(), l.getBlockZ()});
            } else if (TIMES.containsKey(key)) {
                nbt.write(TIMES.get(key), value == null ? 0L : (Long) value);
            } else {
                PluginState.memory(living().getUniqueId(), key, value);
            }
        }

        // --- репутация ({@code Gossips}) ---

        public Map<UUID, Reputation> getReputations() {
            Map<UUID, Map<ReputationType, Integer>> values = new LinkedHashMap<>();
            for (Object entry : nbt.list("Gossips")) {
                if (entry instanceof Map<?, ?> g && EntityNbt.uuidOf(g.get("Target")) != null
                        && g.get("Type") instanceof String type && g.get("Value") instanceof Number value) {
                    values.computeIfAbsent(EntityNbt.uuidOf(g.get("Target")),
                                    k -> new java.util.EnumMap<>(ReputationType.class))
                            .put(ReputationType.valueOf(type.toUpperCase(Locale.ROOT)), value.intValue());
                }
            }
            Map<UUID, Reputation> out = new LinkedHashMap<>();
            values.forEach((id, v) -> out.put(id, new Reputation(v)));
            return out;
        }

        public Reputation getReputation(UUID player) {
            if (player == null) throw new IllegalArgumentException("uniqueId cannot be null");
            Reputation found = getReputations().get(player);
            return found == null ? new Reputation() : found;
        }

        /** Все виды слухов пишутся явно: отсутствующий становится нулём. */
        static List<Map<String, Object>> gossips(Map<UUID, Reputation> reputations) {
            List<Map<String, Object>> out = new ArrayList<>();
            reputations.forEach((id, reputation) -> {
                int[] target = {(int) (id.getMostSignificantBits() >>> 32), (int) id.getMostSignificantBits(),
                    (int) (id.getLeastSignificantBits() >>> 32), (int) id.getLeastSignificantBits()};
                for (ReputationType type : ReputationType.values()) {
                    out.add(EntityNbt.patch("Target", target, "Type", type.name().toLowerCase(Locale.ROOT),
                            "Value", reputation.hasReputationSet(type) ? reputation.getReputation(type) : 0));
                }
            });
            return out;
        }

        public void setReputation(UUID player, Reputation reputation) {
            if (player == null || reputation == null) {
                throw new IllegalArgumentException("uniqueId and reputation cannot be null");
            }
            nbt.write("Gossips", gossips(Map.of(player, reputation)));
        }

        public void setReputations(Map<UUID, Reputation> reputations) {
            if (reputations == null) throw new IllegalArgumentException("reputations cannot be null");
            Map<UUID, Reputation> all = new LinkedHashMap<>();
            getReputations().keySet().forEach(id -> all.put(id, new Reputation()));
            all.putAll(reputations);
            nbt.write("Gossips", gossips(all));
        }

        public void clearReputations() { setReputations(Map.of()); }

        // --- торговля ---

        /** {@code MerchantOffer.updateDemand}. */
        private static void demand(MerchantRecipe r) {
            r.setDemand(r.getDemand() + r.getUses() - (r.getMaxUses() - r.getUses()));
        }

        public void updateDemand() {
            var trader = (org.bukkit.entity.AbstractVillager) living();
            var recipes = new ArrayList<>(trader.getRecipes());
            recipes.forEach(Townsfolk::demand);
            trader.setRecipes(recipes);
        }

        public boolean increaseLevel(int amount) {
            if (amount < 0) throw new IllegalArgumentException("Level earn must be positive");
            int level = (int) EntityNbt.num(nbt.compound("VillagerData"), "level", 1);
            if (amount == 0 || level + amount > 5) return false;
            return nbt.write("cw.increase_level", amount);
        }

        public boolean addTrades(int amount) {
            if (amount < 1) throw new IllegalArgumentException("Amount of trades unlocked must be positive");
            return nbt.write("cw.add_trades", amount);
        }

        public boolean sleep(Location location) {
            if (location == null || !c.world().api.equals(location.getWorld())) {
                throw new IllegalArgumentException("Cannot sleep across worlds");
            }
            nbt.write("cw.sleep",
                    new int[] {location.getBlockX(), location.getBlockY(), location.getBlockZ()});
            return nbt.has("cw.sleeping");
        }

        public void wakeup() {
            if (!nbt.has("cw.sleeping")) throw new IllegalStateException("Cannot wakeup if not sleeping");
            nbt.write("cw.wakeup", true);
        }

        /** {@code Zombie.convertVillagerToZombieVillager}: сделки и слухи не переносятся. */
        public ZombieVillager zombify() {
            Villager villager = (Villager) living();
            ZombieVillager zombie = c.world().api.spawn(villager.getLocation(), ZombieVillager.class);
            zombie.setVillagerType(villager.getVillagerType());
            zombie.setVillagerProfession(villager.getProfession());
            if (villager.customName() != null) zombie.customName(villager.customName());
            villager.remove();
            return zombie;
        }

        public void restock() {
            var trader = (org.bukkit.entity.AbstractVillager) living();
            var recipes = new ArrayList<>(trader.getRecipes());
            recipes.forEach(r -> {
                demand(r);
                r.setUses(0);
            });
            trader.setRecipes(recipes);
            nbt.write("RestocksToday", nbt.i("RestocksToday") + 1);
        }
    }

    static final class Wanderer extends Facet {
        Wanderer(Ctx c) { super(c); }
        public Location getWanderingTowards() {
            int[] p = nbt.ints("WanderTarget");
            return p.length == 3 ? new Location(c.world().api, p[0], p[1], p[2]) : null;
        }
        public void setWanderingTowards(Location l) {
            nbt.write("WanderTarget", l == null ? new int[0]
                    : new int[] {l.getBlockX(), l.getBlockY(), l.getBlockZ()});
        }
    }

    // --- хранитель ---

    static final class WardenFacet extends Facet {
        WardenFacet(Ctx c) { super(c); }

        private Map<UUID, Integer> anger() {
            Map<UUID, Integer> out = new LinkedHashMap<>();
            for (Object entry : nbt.list("cw.warden_anger")) {
                String[] f = String.valueOf(entry).split(" ");
                out.put(UUID.fromString(f[0]), Integer.parseInt(f[1]));
            }
            return out;
        }

        private static Entity need(Entity entity) {
            if (entity == null) throw new IllegalArgumentException("entity cannot be null");
            return entity;
        }

        private void write(Entity entity, int anger) {
            nbt.write("cw.warden_anger_set", entity.getUniqueId() + " " + anger);
        }

        public int getAnger() {
            LivingEntity target = ((Warden) living()).getTarget();
            return target == null ? getHighestAnger() : getAnger(target);
        }
        public int getAnger(Entity entity) { return anger().getOrDefault(need(entity).getUniqueId(), 0); }
        public int getHighestAnger() {
            return anger().values().stream().mapToInt(Integer::intValue).max().orElse(0);
        }
        public void setAnger(Entity entity, int anger) {
            write(need(entity), Math.min(150, anger));
        }
        public void increaseAnger(Entity entity, int amount) {
            write(need(entity), Math.min(150, getAnger(entity) + amount));
        }
        public void clearAnger(Entity entity) { write(need(entity), 0); }

        static Warden.AngerLevel level(int anger) {
            return anger >= 80 ? Warden.AngerLevel.ANGRY
                    : anger >= 40 ? Warden.AngerLevel.AGITATED : Warden.AngerLevel.CALM;
        }

        public Warden.AngerLevel getAngerLevel() { return level(getAnger()); }

        public LivingEntity getEntityAngryAt() {
            var top = anger().entrySet().stream().max(Map.Entry.comparingByValue()).orElse(null);
            if (top == null || level(top.getValue()) != Warden.AngerLevel.ANGRY) return null;
            return Bridge.server.getEntity(top.getKey()) instanceof LivingEntity l ? l : null;
        }
    }

    // --- прочие виды ---

    static final class BatFacet extends Facet {
        BatFacet(Ctx c) { super(c); }
        public boolean isAwake() { return !nbt.bool("cw.bat_resting"); }
        public void setAwake(boolean awake) { nbt.write("cw.bat_resting", !awake); }
        public Location getTargetLocation() {
            int[] p = nbt.ints("cw.bat_target");
            return p.length == 3 ? new Location(c.world().api, p[0], p[1], p[2]) : null;
        }
        public void setTargetLocation(Location l) {
            nbt.write("cw.bat_target", l == null ? new int[0]
                    : new int[] {l.getBlockX(), l.getBlockY(), l.getBlockZ()});
        }
    }

    static final class CopperFacet extends Facet {
        CopperFacet(Ctx c) { super(c); }
        public WeatheringCopperState getWeatheringState() {
            return SpeciesFacets.at(WeatheringCopperState.values(), nbt.i("cw.weather_state"));
        }
        public void setWeatheringState(WeatheringCopperState state) {
            nbt.write("cw.weather_state", SpeciesFacets.need(state).ordinal());
        }
        public CopperGolem.State getGolemState() {
            return SpeciesFacets.at(CopperGolem.State.values(), nbt.i("cw.golem_state"));
        }
        public void setGolemState(CopperGolem.State state) {
            nbt.write("cw.golem_state", SpeciesFacets.need(state).ordinal());
        }
        /** {@code -2} — воск, {@code -1} — таймер не назначен, иначе игровой тик. */
        public CopperGolem.Oxidizing getOxidizing() {
            long at = nbt.l("cw.next_weather_age");
            return at == -2 ? CopperGolem.Oxidizing.waxed()
                    : at == -1 ? CopperGolem.Oxidizing.unset() : CopperGolem.Oxidizing.atTime(at);
        }
        public void setOxidizing(CopperGolem.Oxidizing oxidizing) {
            SpeciesFacets.need(oxidizing);
            long at = oxidizing instanceof CopperGolem.Oxidizing.AtTime t ? t.time()
                    : oxidizing instanceof CopperGolem.Oxidizing.Waxed ? -2 : -1;
            nbt.write("cw.next_weather_age", at);
        }
    }

    static final class ExploredFacet extends Facet {
        ExploredFacet(Ctx c) { super(c); }

        private List<List<Integer>> explored() {
            int[] flat = nbt.ints("cw.sniffer_explored");
            List<List<Integer>> out = new ArrayList<>();
            for (int i = 0; i + 2 < flat.length; i += 3) {
                out.add(List.of(flat[i], flat[i + 1], flat[i + 2]));
            }
            return out;
        }

        private void explored(List<List<Integer>> places) {
            nbt.write("cw.sniffer_explored", places.stream().flatMap(List::stream).mapToInt(Integer::intValue).toArray());
        }

        private static List<Integer> block(Location l) {
            SpeciesFacets.need(l);
            return List.of(l.getBlockX(), l.getBlockY(), l.getBlockZ());
        }

        public java.util.Collection<Location> getExploredLocations() {
            return explored().stream()
                    .map(p -> new Location(c.world().api, p.get(0), p.get(1), p.get(2)))
                    .toList();
        }
        /** {@code Sniffer.storeExploredPosition}: новое — в начало, не больше двадцати. */
        public void addExploredLocation(Location l) {
            if (l == null || !c.world().api.equals(l.getWorld())) return;
            var places = explored();
            if (places.contains(block(l))) return;
            places.add(0, block(l));
            explored(places.subList(0, Math.min(20, places.size())));
        }
        public void removeExploredLocation(Location l) {
            var places = explored();
            if (places.remove(block(l))) explored(places);
        }
    }

    static final class LaserFacet extends Facet {
        LaserFacet(Ctx c) { super(c); }
        /** {@code CraftGuardian.setLaser}: без цели луч не включается. */
        public boolean setLaser(boolean activated) {
            if (activated) {
                if (((Guardian) living()).getTarget() == null) return false;
                nbt.write("cw.guardian_attack_time", -1);
            } else {
                nbt.write("cw.guardian_attack_time", -10, "cw.guardian_beam", false);
            }
            return true;
        }
    }

    static final class CaravanFacet extends Facet {
        CaravanFacet(Ctx c) { super(c); }

        private Llama byId(String key) {
            if (!nbt.has(key)) return null;
            int id = nbt.i(key);
            return c.world().api.getEntitiesByClass(Llama.class).stream()
                    .filter(e -> e.getEntityId() == id).findFirst().orElse(null);
        }

        public boolean inCaravan() { return nbt.has("cw.caravan_head"); }
        public boolean hasCaravanTail() { return nbt.has("cw.caravan_tail"); }
        public Llama getCaravanHead() { return byId("cw.caravan_head"); }
        public Llama getCaravanTail() { return byId("cw.caravan_tail"); }
        public void joinCaravan(Llama head) { nbt.write("cw.caravan_join", SpeciesFacets.need(head).getEntityId()); }
        public void leaveCaravan() { nbt.write("cw.caravan_join", 0); }
    }

    static final class ScaredFacet extends Facet {
        ScaredFacet(Ctx c) { super(c); }
        public boolean isScared() {
            return ((Panda) living()).getCombinedGene() == Panda.Gene.WORRIED && c.world().api.isThundering();
        }
    }

    @SuppressWarnings("deprecation")
    static final class OcelotFacet extends Facet {
        OcelotFacet(Ctx c) { super(c); }
        public boolean isTrusting() { return nbt.bool("cw.ocelot_trusting"); }
        public void setTrusting(boolean trusting) { nbt.write("cw.ocelot_trusting", trusting); }
        public Ocelot.Type getCatType() { return Ocelot.Type.WILD_OCELOT; }
        public void setCatType(Ocelot.Type type) {
            throw new UnsupportedOperationException("Cats are now a different entity!");
        }
    }

    static final class PolarFacet extends Facet {
        PolarFacet(Ctx c) { super(c); }
        public boolean isStanding() { return nbt.bool("cw.polar_bear_guard"); }
        public void setStanding(boolean standing) { nbt.write("cw.polar_bear_guard", standing); }
    }

    static final class ZoglinFacet extends Facet {
        ZoglinFacet(Ctx c) { super(c); }
        public boolean isBaby() { return nbt.i("cw.age") < 0; }
        public boolean isAdult() { return !isBaby(); }
        public void setBaby(boolean baby) { nbt.write("cw.age", baby ? -24000 : 0); }
    }

    /** Устаревшее у зомби: как в CraftBukkit. */
    static final class ZombieLegacy extends Facet {
        ZombieLegacy(Ctx c) { super(c); }
        public boolean isVillager() { return living() instanceof ZombieVillager; }
        public void setVillager(boolean flag) { throw new UnsupportedOperationException("Not supported."); }
        public void setVillagerProfession(Villager.Profession p) {
            throw new UnsupportedOperationException("Not supported.");
        }
        public Villager.Profession getVillagerProfession() { return null; }
        public boolean isArmsRaised() { return nbt.bool("cw.aggressive"); }
        public void setArmsRaised(boolean raised) { nbt.write("cw.aggressive", raised); }
    }

    @SuppressWarnings({"deprecation", "removal"})
    static final class SkeletonLegacy extends Facet {
        SkeletonLegacy(Ctx c) { super(c); }
        public Skeleton.SkeletonType getSkeletonType() {
            return living() instanceof WitherSkeleton ? Skeleton.SkeletonType.WITHER
                    : living() instanceof Stray ? Skeleton.SkeletonType.STRAY : Skeleton.SkeletonType.NORMAL;
        }
        public void setSkeletonType(Skeleton.SkeletonType type) {
            throw new UnsupportedOperationException("Not supported.");
        }
    }

    static final class EndermiteLegacy extends Facet {
        EndermiteLegacy(Ctx c) { super(c); }
        public boolean isPlayerSpawned() { return false; }
        public void setPlayerSpawned(boolean spawned) { /* `CraftEndermite`: ничего. */ }
    }

    @SuppressWarnings({"deprecation", "removal"})
    static final class CarriedLegacy extends Facet {
        CarriedLegacy(Ctx c) { super(c); }
        public org.bukkit.material.MaterialData getCarriedMaterial() {
            var block = ((Enderman) living()).getCarriedBlock();
            return new org.bukkit.material.MaterialData(block == null ? org.bukkit.Material.AIR : block.getMaterial());
        }
        public void setCarriedMaterial(org.bukkit.material.MaterialData material) {
            ((Enderman) living()).setCarriedBlock(
                    SpeciesFacets.need(material).getItemType().createBlockData());
        }
    }

    static final class ShiverFacet extends Facet {
        ShiverFacet(Ctx c) { super(c); }
        public void setShivering(boolean shivering) { nbt.write("cw.strider_suffocating", shivering); }
    }

    static final class CreakingFacet extends Facet {
        CreakingFacet(Ctx c) { super(c); }
        public Location getHome() {
            int[] p = nbt.ints("cw.creaking_home");
            return p.length == 3 ? new Location(c.world().api, p[0], p[1], p[2]) : null;
        }
    }

    static final class LifeFacet extends Facet {
        LifeFacet(Ctx c) { super(c); }
        public void setLifeTicks(int ticks) { nbt.write("cw.limited_life", Math.max(0, ticks)); }
    }

    static final class DyingDragon extends Facet {
        DyingDragon(Ctx c) { super(c); }
        public int getDeathAnimationTicks() { return nbt.i("cw.death_time"); }
    }

    /** Бурая грибная корова копит один эффект супа. */
    static final class StewFacet extends Facet {
        StewFacet(Ctx c) { super(c); }

        public List<SuspiciousEffectEntry> getStewEffects() {
            List<SuspiciousEffectEntry> out = new ArrayList<>();
            for (Object o : nbt.list("stew_effects")) {
                if (o instanceof Map<?, ?> m && m.get("id") instanceof String id) {
                    PotionEffectType type = org.bukkit.Registry.MOB_EFFECT.get(NamespacedKey.fromString(id));
                    if (type != null) {
                        int duration = m.get("duration") instanceof Number n ? n.intValue() : 160;
                        out.add(SuspiciousEffectEntry.create(type, duration));
                    }
                }
            }
            return out;
        }

        public void setStewEffects(List<SuspiciousEffectEntry> effects) {
            nbt.write("stew_effects", effects.stream().limit(1)
                    .map(e -> Map.of("id", e.effect().getKey().toString(), "duration", e.duration()))
                    .toList());
        }

        public boolean hasEffectsForNextStew() { return !getStewEffects().isEmpty(); }
        public void clearEffectsForNextStew() { setStewEffects(List.of()); }

        public List<PotionEffect> getEffectsForNextStew() {
            return getStewEffects().stream().map(e -> e.effect().createEffect(e.duration(), 0)).toList();
        }

        public boolean hasEffectForNextStew(PotionEffectType type) {
            return getStewEffects().stream().anyMatch(e -> e.effect().equals(type));
        }

        public boolean addEffectToNextStew(SuspiciousEffectEntry entry, boolean overwrite) {
            if (!overwrite && hasEffectForNextStew(entry.effect())) return false;
            setStewEffects(List.of(entry));
            return true;
        }

        public boolean addEffectToNextStew(PotionEffect effect, boolean overwrite) {
            return addEffectToNextStew(
                    SuspiciousEffectEntry.create(effect.getType(), effect.getDuration()), overwrite);
        }

        public boolean removeEffectFromNextStew(PotionEffectType type) {
            if (!hasEffectForNextStew(type)) return false;
            clearEffectsForNextStew();
            return true;
        }
    }

    static final class FoodFacet extends Facet {
        FoodFacet(Ctx c) { super(c); }
        public boolean isBreedItem(Material material) {
            return "true".equals(
                    Bridge.world("entity food " + c.id + " " + material.getKey()));
        }
        public boolean isBreedItem(ItemStack stack) { return isBreedItem(stack.getType()); }
    }

    static final class DanceFacet extends Facet {
        DanceFacet(Ctx c) { super(c); }
        public boolean isDancing() { return nbt.bool("cw.piglin_dancing"); }
        public void setDancing(boolean dancing) { nbt.write("cw.piglin_dancing", dancing); }
        public boolean isChargingCrossbow() { return nbt.bool("cw.piglin_charging"); }
        public void setChargingCrossbow(boolean charging) { nbt.write("cw.piglin_charging", charging); }
    }

    static final class InvulFacet extends Facet {
        InvulFacet(Ctx c) { super(c); }
        public int getInvulnerableTicks() { return nbt.i("cw.wither_invul"); }
        public void setInvulnerableTicks(int ticks) {
            if (ticks < 0) throw new IllegalArgumentException("ticks must be >= 0");
            nbt.write("cw.wither_invul", ticks);
        }
        public int getInvulnerabilityTicks() { return getInvulnerableTicks(); }
        public void setInvulnerabilityTicks(int ticks) { setInvulnerableTicks(ticks); }
        /** {@code WitherBoss.makeInvulnerable}. */
        public void enterInvulnerabilityPhase() { setInvulnerableTicks(220); }
    }

    static final class CrystalFacet extends Facet {
        CrystalFacet(Ctx c) { super(c); }
        public Location getBeamTarget() {
            int[] p = nbt.ints("cw.beam_target");
            return p.length == 3 ? new Location(c.world().api, p[0], p[1], p[2]) : null;
        }
        public void setBeamTarget(Location l) {
            if (l != null && !c.world().api.equals(l.getWorld())) {
                throw new IllegalArgumentException("Cannot set beam target location to different world");
            }
            nbt.write("cw.beam_target", l == null ? new int[0]
                    : new int[] {l.getBlockX(), l.getBlockY(), l.getBlockZ()});
        }
        public boolean isShowingBottom() { return nbt.bool("cw.show_bottom"); }
        public void setShowingBottom(boolean showing) { nbt.write("cw.show_bottom", showing); }
    }

    static final class BucketFacet extends Facet {
        BucketFacet(Ctx c) { super(c); }
        public boolean isFromBucket() { return nbt.bool("cw.from_bucket"); }
        public void setFromBucket(boolean fromBucket) { nbt.write("cw.from_bucket", fromBucket); }
        public org.bukkit.inventory.ItemStack getBaseBucketItem() {
            var bucket = org.bukkit.Material.getMaterial(c.api.get().getType().name() + "_BUCKET");
            return bucket == null ? org.bukkit.inventory.ItemStack.empty() : new org.bukkit.inventory.ItemStack(bucket);
        }
        public org.bukkit.Sound getPickupSound() {
            return c.api.get() instanceof Axolotl ? org.bukkit.Sound.ITEM_BUCKET_FILL_AXOLOTL
                    : c.api.get() instanceof Tadpole ? org.bukkit.Sound.ITEM_BUCKET_FILL_TADPOLE
                    : org.bukkit.Sound.ITEM_BUCKET_FILL_FISH;
        }
    }

    static final class CheerFacet extends Facet {
        CheerFacet(Ctx c) { super(c); }
        public org.bukkit.Sound getCelebrationSound() {
            var key = org.bukkit.NamespacedKey.minecraft(
                    "entity." + c.api.get().getType().getKey().getKey() + ".celebrate");
            return org.bukkit.Registry.SOUNDS.get(key);
        }
    }

    static final class DuplicateFacet extends Facet {
        DuplicateFacet(Ctx c) { super(c); }
        /** {@code Allay.duplicateAllay}: копия рядом, перезарядка обоим. */
        public Allay duplicateAllay() {
            Allay self = (Allay) living();
            Allay copy = c.world().api.spawn(self.getLocation(), Allay.class);
            for (Allay allay : List.of(self, copy)) {
                allay.setDuplicationCooldown(6000);
                allay.setCanDuplicate(false);
            }
            return copy;
        }
    }
}
