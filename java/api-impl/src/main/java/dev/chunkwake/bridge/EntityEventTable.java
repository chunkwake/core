package dev.chunkwake.bridge;

import com.destroystokyo.paper.event.entity.CreeperIgniteEvent;
import com.destroystokyo.paper.event.entity.EntityAddToWorldEvent;
import com.destroystokyo.paper.event.entity.EntityRemoveFromWorldEvent;
import com.destroystokyo.paper.event.entity.PreCreatureSpawnEvent;
import com.destroystokyo.paper.event.entity.PreSpawnerSpawnEvent;
import com.destroystokyo.paper.event.entity.SkeletonHorseTrapEvent;
import com.destroystokyo.paper.event.entity.ThrownEggHatchEvent;
import com.destroystokyo.paper.event.entity.WitchThrowPotionEvent;
import io.papermc.paper.event.entity.ElderGuardianAppearanceEvent;
import io.papermc.paper.event.entity.EntityEquipmentChangedEvent;
import io.papermc.paper.event.entity.EntityMoveEvent;
import io.papermc.paper.event.entity.EntityPushedByEntityAttackEvent;
import io.papermc.paper.event.entity.PufferFishStateChangeEvent;
import io.papermc.paper.event.entity.WardenAngerChangeEvent;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.DyeColor;
import org.bukkit.ExplosionResult;
import org.bukkit.Location;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.block.CreatureSpawner;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.AnimalTamer;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.HumanEntity;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.*;
import org.bukkit.event.player.PlayerBucketEntityEvent;
import org.bukkit.event.player.PlayerEggThrowEvent;
import org.bukkit.event.player.PlayerUnleashEntityEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.potion.PotionEffect;
import org.bukkit.util.Vector;

/**
 * События таблицы {@link EventTable}: область «Entity» (номера 170–239,
 * {@code live::Event}; сторона Rust — {@code play/entity_events.rs}).
 */
final class EntityEventTable {
    private EntityEventTable() {}

    static final int KNOCKBACK = 170;
    static final int PUSHED = 171;
    static final int REGAIN = 172;
    static final int COMBUST = 173;
    static final int PRIME = 174;
    static final int EXPLODE = 175;
    static final int CHANGE_BLOCK = 176;
    static final int SPAWN = 177;
    static final int ITEM_SPAWN = 178;
    static final int ITEM_DESPAWN = 179;
    static final int ITEM_MERGE = 180;
    static final int PLACE = 181;
    static final int TELEPORT = 182;
    static final int TAME = 183;
    static final int TRANSFORM = 184;
    static final int UNLEASH = 185;
    static final int PLAYER_LEASH = 186;
    static final int PLAYER_UNLEASH = 187;
    static final int LOVE = 188;
    static final int MOUNT = 189;
    static final int DISMOUNT = 190;
    static final int ADD_TO_WORLD = 191;
    static final int REMOVE_FROM_WORLD = 192;
    static final int REMOVE = 193;
    static final int POTION_SPLASH = 194;
    static final int LINGERING = 195;
    static final int CLOUD_APPLY = 196;
    static final int FIREWORK = 198;
    static final int EXP_BOTTLE = 199;
    static final int EGG = 200;
    static final int SPELL = 201;
    static final int CREEPER_POWER = 202;
    static final int CREEPER_IGNITE = 203;
    static final int DRAGON_PHASE = 204;
    static final int SHEEP_DYE = 205;
    static final int SHEEP_REGROW = 206;
    static final int BARTER = 207;
    static final int PIG_ANGER = 208;
    static final int INTERACT = 209;
    static final int SHOOT_BOW = 210;
    static final int PICKUP = 211;
    static final int DROP = 212;
    static final int BUCKET = 213;
    static final int SPAWNER_SPAWN = 214;
    static final int PRE_SPAWNER = 215;
    static final int PRE_CREATURE = 216;
    static final int BREAK_DOOR = 217;
    static final int STRIDER = 218;
    static final int MOVE = 219;
    static final int WITCH_THROW = 220;
    static final int SKELETON_TRAP = 221;
    static final int ELDER = 222;
    static final int WARDEN = 223;
    static final int PUFFER = 224;
    static final int EQUIPMENT = 226;

    static void register() {
        registerDamage();
        registerWorld();
        registerLife();
        registerMob();
    }

    /** Отбрасывание, здоровье, огонь и взрывы. */
    private static void registerDamage() {
        EventTable.on(KNOCKBACK, EntityEventTable::knockback,
                io.papermc.paper.event.entity.EntityKnockbackEvent.getHandlerList(),
                org.bukkit.event.entity.EntityKnockbackEvent.getHandlerList());
        EventTable.on(PUSHED, c -> {
            Entity e = c.entity(0);
            Entity by = c.entity(1);
            if (e == null || by == null) {
                return "";
            }
            var event = new EntityPushedByEntityAttackEvent(e,
                    io.papermc.paper.event.entity.EntityKnockbackEvent.Cause.PUSH, by,
                    new Vector(c.d(2), c.d(3), c.d(4)));
            return c.call(event) ? "c" : vector(event.getKnockback());
        }, EntityPushedByEntityAttackEvent.getHandlerList());
        EventTable.on(REGAIN, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new EntityRegainHealthEvent(e, c.d(1),
                    c.of(EntityRegainHealthEvent.RegainReason.class, 2));
            return c.call(event) ? "c" : String.valueOf((float) event.getAmount());
        }, EntityRegainHealthEvent.getHandlerList());
        EventTable.on(COMBUST, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            String by = c.line(1);
            EntityCombustEvent event;
            if (by.startsWith("B ")) {
                String[] p = by.split(" ");
                event = new EntityCombustByBlockEvent(c.world().getBlockAt(Integer.parseInt(p[1]),
                        Integer.parseInt(p[2]), Integer.parseInt(p[3])), e, c.fl(1));
            } else if (c.entity(by) instanceof Entity source) {
                event = new EntityCombustByEntityEvent(source, e, c.fl(1));
            } else {
                event = new EntityCombustEvent(e, c.fl(1));
            }
            return c.call(event) ? "c" : String.valueOf(event.getDuration());
        }, EntityCombustEvent.getHandlerList());
        EventTable.on(PRIME, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new ExplosionPrimeEvent(e, c.fl(1), c.b(2));
            return c.call(event) ? "c" : event.getRadius() + " " + (event.getFire() ? 1 : 0);
        }, ExplosionPrimeEvent.getHandlerList());
        EventTable.on(EXPLODE, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            List<Block> blocks = c.blocks(c.line(1));
            var event = new EntityExplodeEvent(e, c.at(1), blocks, c.fl(4),
                    ExplosionResult.DESTROY_WITH_DECAY);
            boolean cancelled = c.call(event);
            StringBuilder out = new StringBuilder(cancelled ? "c " : "").append(event.getYield()).append('\n');
            for (Block b : event.blockList()) {
                out.append(b.getX()).append(',').append(b.getY()).append(',').append(b.getZ()).append(';');
            }
            return out.toString();
        }, EntityExplodeEvent.getHandlerList());
    }

    /** Блоки, предметы, появления, перемещения. */
    private static void registerWorld() {
        EventTable.on(CHANGE_BLOCK, c -> {
            Entity e = c.entity(0);
            BlockData data = c.server.api.createBlockData(c.line(1));
            return e == null ? "" : c.cancel(new EntityChangeBlockEvent(e, c.block(1), data));
        }, EntityChangeBlockEvent.getHandlerList());
        EventTable.on(BREAK_DOOR, c -> {
            if (!(c.entity(0) instanceof LivingEntity e)) {
                return "";
            }
            return c.cancel(new EntityBreakDoorEvent(e, c.block(1), c.server.api.createBlockData(c.line(1))));
        }, EntityBreakDoorEvent.getHandlerList(), EntityChangeBlockEvent.getHandlerList());
        EventTable.on(SPAWN, c -> {
            Entity e = c.entity(0);
            return e == null ? "" : c.cancel(new EntitySpawnEvent(e));
        }, EntitySpawnEvent.getHandlerList());
        EventTable.on(ITEM_SPAWN, c -> c.entity(0) instanceof Item i
                ? c.cancel(new ItemSpawnEvent(i, c.at(1))) : "",
                ItemSpawnEvent.getHandlerList(), EntitySpawnEvent.getHandlerList());
        EventTable.on(ITEM_DESPAWN, c -> c.entity(0) instanceof Item i
                ? c.cancel(new ItemDespawnEvent(i, c.at(1))) : "", ItemDespawnEvent.getHandlerList());
        EventTable.on(ITEM_MERGE, c -> c.entity(0) instanceof Item a && c.entity(1) instanceof Item b
                ? c.cancel(new ItemMergeEvent(a, b)) : "", ItemMergeEvent.getHandlerList());
        EventTable.on(DROP, c -> {
            Entity e = c.entity(0);
            return e != null && c.entity(1) instanceof Item i
                    ? c.cancel(new EntityDropItemEvent(e, i)) : "";
        }, EntityDropItemEvent.getHandlerList());
        EventTable.on(PLACE, c -> {
            Entity e = c.entity(0);
            Player p = c.player(c.f(1));
            if (e == null) {
                return "";
            }
            return c.cancel(new EntityPlaceEvent(e, p, c.block(2), c.face(5), c.of(EquipmentSlot.class, 6)));
        }, EntityPlaceEvent.getHandlerList());
        EventTable.on(TELEPORT, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new EntityTeleportEvent(e, c.at(1), c.at(4));
            if (c.call(event)) {
                return "c";
            }
            Location to = event.getTo();
            return to == null ? "c" : to.getX() + " " + to.getY() + " " + to.getZ();
        }, EntityTeleportEvent.getHandlerList());
        EventTable.on(ADD_TO_WORLD, c -> {
            for (int i = 0; i < c.lines(); i++) {
                if (c.entity(c.line(i)) instanceof Entity e) {
                    c.call(new EntityAddToWorldEvent(e, c.world()));
                }
            }
            return "";
        }, EntityAddToWorldEvent.getHandlerList());
        EventTable.on(REMOVE_FROM_WORLD, c -> {
            for (int i = 0; i < c.lines(); i++) {
                if (c.entity(c.line(i).split(" ")[0]) instanceof Entity e) {
                    c.call(new EntityRemoveFromWorldEvent(e, c.world()));
                }
            }
            return "";
        }, EntityRemoveFromWorldEvent.getHandlerList());
        EventTable.on(REMOVE, c -> {
            for (int i = 0; i < c.lines(); i++) {
                String[] f = c.line(i).split(" ");
                if (f.length == 2 && c.entity(f[0]) instanceof Entity e) {
                    var cause = EntityRemoveEvent.Cause.valueOf(f[1]);
                    PluginState.removed(e.getUniqueId(), cause);
                    c.call(new EntityRemoveEvent(e, cause));
                }
            }
            return "";
        }, EntityRemoveEvent.getHandlerList());
        EventTable.on(MOVE, EntityEventTable::move, EntityMoveEvent.getHandlerList());
        EventTable.on(INTERACT, c -> {
            Entity e = c.entity(0);
            return e == null ? "" : c.cancel(new EntityInteractEvent(e, c.block(1)));
        }, EntityInteractEvent.getHandlerList());
    }

    /** Приручение, поводки, посадка, превращения, разведение, спавн. */
    private static void registerLife() {
        EventTable.on(TAME, c -> {
            if (!(c.entity(0) instanceof LivingEntity e)) {
                return "";
            }
            AnimalTamer owner = c.server.getOfflinePlayer(UUID.fromString(c.f(1)));
            return c.cancel(new EntityTameEvent(e, owner));
        }, EntityTameEvent.getHandlerList());
        EventTable.on(TRANSFORM, c -> {
            Entity e = c.entity(0);
            Entity to = c.entity(2);
            if (e == null || to == null) {
                return "";
            }
            return c.cancel(new EntityTransformEvent(e, new ArrayList<>(List.of(to)),
                    c.of(EntityTransformEvent.TransformReason.class, 1)));
        }, EntityTransformEvent.getHandlerList());
        EventTable.on(UNLEASH, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new EntityUnleashEvent(e, c.of(EntityUnleashEvent.UnleashReason.class, 1), c.b(2));
            c.call(event);
            return event.isDropLeash() ? "1" : "0";
        }, EntityUnleashEvent.getHandlerList());
        EventTable.on(PLAYER_LEASH, c -> {
            Entity e = c.entity(0);
            Entity holder = c.entity(1);
            Player p = c.player(c.f(2));
            if (e == null || holder == null || p == null) {
                return "";
            }
            return c.cancel(new PlayerLeashEntityEvent(e, holder, p, c.of(EquipmentSlot.class, 3)));
        }, PlayerLeashEntityEvent.getHandlerList());
        EventTable.on(PLAYER_UNLEASH, c -> {
            Entity e = c.entity(0);
            Player p = c.player(c.f(1));
            if (e == null || p == null) {
                return "";
            }
            var event = new PlayerUnleashEntityEvent(e, p, c.of(EquipmentSlot.class, 2), c.b(3));
            return c.call(event) ? "c" : event.isDropLeash() ? "1" : "0";
        }, PlayerUnleashEntityEvent.getHandlerList(), EntityUnleashEvent.getHandlerList());
        EventTable.on(LOVE, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.Animals a)) {
                return "";
            }
            HumanEntity by = c.player(c.f(1));
            var event = new EntityEnterLoveModeEvent(a, by, c.i(2));
            return c.call(event) ? "c" : String.valueOf(event.getTicksInLove());
        }, EntityEnterLoveModeEvent.getHandlerList());
        EventTable.on(MOUNT, c -> {
            Entity e = c.entity(0);
            Entity on = c.entity(1);
            return e == null || on == null ? "" : c.cancel(new EntityMountEvent(e, on));
        }, EntityMountEvent.getHandlerList());
        EventTable.on(DISMOUNT, c -> {
            Entity e = c.entity(0);
            Entity on = c.entity(1);
            return e == null || on == null ? "" : c.cancel(new EntityDismountEvent(e, on, c.b(2)));
        }, EntityDismountEvent.getHandlerList());
        EventTable.on(CREEPER_IGNITE, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.Creeper creeper)) {
                return "";
            }
            var event = new CreeperIgniteEvent(creeper, c.b(1));
            return c.call(event) || !event.isIgnited() ? "c" : "";
        }, CreeperIgniteEvent.getHandlerList());
        EventTable.on(CREEPER_POWER, c -> c.entity(0) instanceof org.bukkit.entity.Creeper creeper
                ? c.cancel(new CreeperPowerEvent(creeper, c.of(CreeperPowerEvent.PowerCause.class, 1)))
                : "", CreeperPowerEvent.getHandlerList());
        EventTable.on(BUCKET, c -> {
            Player p = c.player(c.f(1));
            Entity e = c.entity(0);
            if (p == null || e == null) {
                return "";
            }
            // `callPlayerFishBucketEvent`: для рыбы — подкласс `PlayerBucketFishEvent`.
            @SuppressWarnings("deprecation")
            PlayerBucketEntityEvent event = e instanceof org.bukkit.entity.Fish fish
                    ? new org.bukkit.event.player.PlayerBucketFishEvent(p, fish, c.stackOrAir(1),
                            c.stackOrAir(2), c.of(EquipmentSlot.class, 2))
                    : new PlayerBucketEntityEvent(p, e, c.stackOrAir(1), c.stackOrAir(2),
                            c.of(EquipmentSlot.class, 2));
            return c.cancel(event);
        }, PlayerBucketEntityEvent.getHandlerList());
        EventTable.on(SHEEP_DYE, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.Sheep sheep)) {
                return "";
            }
            var event = new SheepDyeWoolEvent(sheep, c.of(DyeColor.class, 1), c.player(c.f(2)));
            return c.call(event) ? "c" : event.getColor().name();
        }, SheepDyeWoolEvent.getHandlerList());
        EventTable.on(SHEEP_REGROW, c -> c.entity(0) instanceof org.bukkit.entity.Sheep sheep
                ? c.cancel(new SheepRegrowWoolEvent(sheep)) : "", SheepRegrowWoolEvent.getHandlerList());
        EventTable.on(EGG, EntityEventTable::egg,
                ThrownEggHatchEvent.getHandlerList(), PlayerEggThrowEvent.getHandlerList());
        EventTable.on(SPAWNER_SPAWN, c -> {
            Entity e = c.entity(0);
            if (e == null || !(c.block(1).getState() instanceof CreatureSpawner spawner)) {
                return "";
            }
            return c.cancel(new SpawnerSpawnEvent(e, spawner));
        }, SpawnerSpawnEvent.getHandlerList());
        EventTable.on(PRE_SPAWNER, c -> {
            EntityType type = EntityType.fromName(c.f(0));
            if (type == null) {
                return "";
            }
            var event = new PreSpawnerSpawnEvent(c.at(1), type, c.at(4));
            boolean cancelled = c.call(event);
            return cancelled ? event.shouldAbortSpawn() ? "a" : "c" : "";
        }, PreSpawnerSpawnEvent.getHandlerList());
        EventTable.on(PRE_CREATURE, c -> {
            EntityType type = EntityType.fromName(c.f(0));
            if (type == null) {
                return "";
            }
            var event = new PreCreatureSpawnEvent(c.at(1), type,
                    c.of(CreatureSpawnEvent.SpawnReason.class, 4));
            return c.cancel(event);
        }, PreCreatureSpawnEvent.getHandlerList());
    }

    /** Поведение мобов и снаряды. */
    private static void registerMob() {
        EventTable.on(POTION_SPLASH, EntityEventTable::splash, PotionSplashEvent.getHandlerList());
        EventTable.on(LINGERING, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.AreaEffectCloud cloud)) {
                return "";
            }
            var potion = Potion.of(c, c.at(1), ItemStack.of(org.bukkit.Material.LINGERING_POTION));
            return c.cancel(new LingeringPotionSplashEvent(potion, cloud));
        }, LingeringPotionSplashEvent.getHandlerList());
        EventTable.on(CLOUD_APPLY, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.AreaEffectCloud cloud)) {
                return "";
            }
            List<LivingEntity> targets = new ArrayList<>();
            Map<LivingEntity, String> tokens = new java.util.IdentityHashMap<>();
            for (String token : c.line(1).split(" ")) {
                if (c.entity(token) instanceof LivingEntity e) {
                    targets.add(e);
                    tokens.put(e, token);
                }
            }
            var event = new AreaEffectCloudApplyEvent(cloud, targets);
            if (c.call(event)) {
                return "c";
            }
            StringBuilder out = new StringBuilder("=");
            for (LivingEntity e : event.getAffectedEntities()) {
                String token = tokens.get(e);
                if (token != null) {
                    out.append(' ').append(token);
                }
            }
            return out.toString();
        }, AreaEffectCloudApplyEvent.getHandlerList());
        EventTable.on(FIREWORK, c -> c.entity(0) instanceof org.bukkit.entity.Firework f
                ? c.cancel(new FireworkExplodeEvent(f)) : "", FireworkExplodeEvent.getHandlerList());
        EventTable.on(EXP_BOTTLE, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.ThrownExpBottle bottle)) {
                return "";
            }
            var event = new ExpBottleEvent(bottle, c.i(1));
            return c.call(event) ? "c" : String.valueOf(event.getExperience());
        }, ExpBottleEvent.getHandlerList());
        EventTable.on(SPELL, c -> c.entity(0) instanceof org.bukkit.entity.Spellcaster s
                ? c.cancel(new EntitySpellCastEvent(s, c.of(org.bukkit.entity.Spellcaster.Spell.class, 1)))
                : "", EntitySpellCastEvent.getHandlerList());
        EventTable.on(DRAGON_PHASE, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.EnderDragon dragon)) {
                return "";
            }
            var event = new EnderDragonChangePhaseEvent(dragon,
                    c.of(org.bukkit.entity.EnderDragon.Phase.class, 1),
                    c.of(org.bukkit.entity.EnderDragon.Phase.class, 2));
            return c.call(event) ? "c" : event.getNewPhase().name();
        }, EnderDragonChangePhaseEvent.getHandlerList());
        EventTable.on(BARTER, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.Piglin piglin)) {
                return "";
            }
            List<ItemStack> outcome = new ArrayList<>();
            for (int i = 2; i < c.lines(); i++) {
                if (c.stack(i) instanceof ItemStack s) {
                    outcome.add(s);
                }
            }
            var event = new PiglinBarterEvent(piglin, c.stackOrAir(1), outcome);
            if (c.call(event)) {
                return "c";
            }
            StringBuilder out = new StringBuilder("=");
            for (ItemStack s : event.getOutcome()) {
                out.append('\n').append(EventTable.line(s));
            }
            return out.toString();
        }, PiglinBarterEvent.getHandlerList());
        EventTable.on(PIG_ANGER, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.PigZombie pig)) {
                return "";
            }
            var event = new PigZombieAngerEvent(pig, c.entity(1), c.i(2));
            return c.call(event) ? "c" : String.valueOf(event.getNewAnger());
        }, PigZombieAngerEvent.getHandlerList());
        EventTable.on(SHOOT_BOW, c -> {
            if (!(c.entity(0) instanceof LivingEntity shooter) || !(c.entity(1) instanceof Entity shot)) {
                return "";
            }
            ItemStack bow = c.stack(1);
            return c.cancel(new EntityShootBowEvent(shooter, bow, null, shot, EquipmentSlot.HAND,
                    c.fl(2), false));
        }, EntityShootBowEvent.getHandlerList());
        EventTable.on(PICKUP, c -> c.entity(0) instanceof LivingEntity e && c.entity(1) instanceof Item i
                ? c.cancel(new EntityPickupItemEvent(e, i, c.i(2))) : "",
                EntityPickupItemEvent.getHandlerList());
        EventTable.on(STRIDER, c -> c.entity(0) instanceof org.bukkit.entity.Strider s
                ? c.cancel(new StriderTemperatureChangeEvent(s, c.b(1))) : "",
                StriderTemperatureChangeEvent.getHandlerList());
        EventTable.on(WITCH_THROW, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.Witch witch)) {
                return "";
            }
            ItemStack potion = ItemStack.of(org.bukkit.Material.SPLASH_POTION);
            if (potion.getItemMeta() instanceof org.bukkit.inventory.meta.PotionMeta meta) {
                meta.setBasePotionType(org.bukkit.potion.PotionType.valueOf(
                        c.f(2).replace("minecraft:", "").toUpperCase(java.util.Locale.ROOT)));
                potion.setItemMeta(meta);
            }
            LivingEntity target = c.entity(1) instanceof LivingEntity l ? l : null;
            return c.cancel(new WitchThrowPotionEvent(witch, target, potion));
        }, WitchThrowPotionEvent.getHandlerList());
        EventTable.on(SKELETON_TRAP, c -> {
            if (!(c.entity(0) instanceof org.bukkit.entity.SkeletonHorse horse)) {
                return "";
            }
            List<HumanEntity> near = new ArrayList<>();
            for (int i = 1; !c.f(i).equals("-") && !c.f(i).isEmpty(); i++) {
                if (c.player(c.f(i)) instanceof Player p) {
                    near.add(p);
                }
            }
            return c.cancel(new SkeletonHorseTrapEvent(horse, near));
        }, SkeletonHorseTrapEvent.getHandlerList());
        EventTable.on(ELDER, c -> {
            Player p = c.player(c.f(1));
            return p != null && c.entity(0) instanceof org.bukkit.entity.ElderGuardian g
                    ? c.cancel(new ElderGuardianAppearanceEvent(g, p)) : "";
        }, ElderGuardianAppearanceEvent.getHandlerList());
        EventTable.on(WARDEN, c -> {
            Entity about = c.entity(1);
            if (about == null || !(c.entity(0) instanceof org.bukkit.entity.Warden w)) {
                return "";
            }
            var event = new WardenAngerChangeEvent(w, about, c.i(2), c.i(3));
            return c.call(event) ? "c" : String.valueOf(event.getNewAnger());
        }, WardenAngerChangeEvent.getHandlerList());
        EventTable.on(PUFFER, c -> c.entity(0) instanceof org.bukkit.entity.PufferFish f
                ? c.cancel(new PufferFishStateChangeEvent(f, c.i(1))) : "",
                PufferFishStateChangeEvent.getHandlerList());
        // 323: EntityPortalEvent, ответ как у PlayerPortalEvent.
        EventTable.on(323, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            int search = c.i(8);
            Location to = new Location(c.server.world(c.f(7)).api, c.d(2), c.d(3), c.d(4), c.fl(5), c.fl(6));
            var event = new org.bukkit.event.entity.EntityPortalEvent(e, e.getLocation(), to.clone(), search, true,
                    16, c.of(org.bukkit.PortalType.class, 1));
            if (c.call(event) || event.getTo() == null || event.getTo().getWorld() == null) {
                return "c";
            }
            if (event.getTo().equals(to) && event.getSearchRadius() == search && event.getCanCreatePortal()) {
                return "";
            }
            return "p " + place(event.getTo()) + " " + event.getSearchRadius() + " "
                    + (event.getCanCreatePortal() ? 1 : 0);
        }, org.bukkit.event.entity.EntityPortalEvent.getHandlerList());
        // 324: EntityTeleportEvent, затем EntityPortalExitEvent.
        EventTable.on(324, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            Location to = new Location(c.server.world(c.f(6)).api, c.d(1), c.d(2), c.d(3), c.fl(4), c.fl(5));
            var teleport = new EntityTeleportEvent(e, e.getLocation(), to.clone());
            if (c.call(teleport) || teleport.getTo() == null) {
                return "c";
            }
            var before = new org.bukkit.util.Vector(c.d(7), c.d(8), c.d(9));
            var after = new org.bukkit.util.Vector(c.d(10), c.d(11), c.d(12));
            if (!teleport.getTo().equals(to)) {
                to = teleport.getTo();
                after = new org.bukkit.util.Vector();
            }
            var exit = new org.bukkit.event.entity.EntityPortalExitEvent(e, e.getLocation(), to.clone(), before,
                    after.clone());
            if (c.call(exit) || exit.getTo() == null) {
                var world = to.getWorld();
                to = exit.getFrom().clone();
                to.setWorld(world);
                after = exit.getBefore();
            } else {
                to = exit.getTo();
                after = exit.getAfter();
            }
            return place(to) + " " + after.getX() + " " + after.getY() + " " + after.getZ();
        }, EntityTeleportEvent.getHandlerList(), org.bukkit.event.entity.EntityPortalExitEvent.getHandlerList());
        EventTable.on(325, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new io.papermc.paper.event.entity.EntityPortalReadyEvent(e, c.server.world(c.f(2)).api,
                    c.of(org.bukkit.PortalType.class, 1));
            if (c.call(event) || event.getTargetWorld() == null) {
                return "c";
            }
            return WorldImpl.of(event.getTargetWorld()).dim;
        }, io.papermc.paper.event.entity.EntityPortalReadyEvent.getHandlerList());
        // 326: сущности сменили мир; обёртки узнают об этом отсюда.
        EventTable.on(326, c -> {
            WorldImpl world = c.server.world(c.f(0));
            for (String id : c.arg.substring(c.arg.indexOf(' ') + 1).split(" ")) {
                EntityFacet.MOVED.put(Integer.parseInt(id), world);
            }
            return "";
        });
        // 322: настройка моба кодом плагина до его появления.
        EventTable.on(322, c -> {
            MobImpl.init(Long.parseLong(c.f(0)), MobImpl.of(c.world, c.i(1), c.f(2)));
            return "";
        });
        EventTable.on(EQUIPMENT, EntityEventTable::equipment, EntityEquipmentChangedEvent.getHandlerList());
        // 346: `сущность было стало сброс` → `c` или новое число стрел.
        EventTable.on(346, c -> {
            if (!(c.entity(0) instanceof LivingEntity e)) {
                return "";
            }
            var event = new org.bukkit.event.entity.ArrowBodyCountChangeEvent(e, c.i(1), c.i(2), c.b(3));
            return c.call(event) ? "c" : Integer.toString(event.getNewAmount());
        }, org.bukkit.event.entity.ArrowBodyCountChangeEvent.getHandlerList());
        // 347: `кого кто`.
        EventTable.on(347, c -> {
            Entity pushed = c.entity(0);
            Entity by = c.entity(1);
            return pushed != null && by != null
                    && c.call(new io.papermc.paper.event.entity.EntityCollideWithEntityEvent(pushed, by)) ? "c" : "";
        }, io.papermc.paper.event.entity.EntityCollideWithEntityEvent.getHandlerList());
        // 349: `повозка x y z vx vy vz`.
        EventTable.on(349, c -> {
            if (c.entity(0) instanceof org.bukkit.entity.Vehicle v) {
                c.call(new org.bukkit.event.vehicle.VehicleBlockCollisionEvent(v,
                        c.world().getBlockAt(c.i(1), c.i(2), c.i(3)), new Vector(Double.parseDouble(c.f(4)),
                                Double.parseDouble(c.f(5)), Double.parseDouble(c.f(6)))));
            }
            return "";
        }, org.bukkit.event.vehicle.VehicleBlockCollisionEvent.getHandlerList());
        // 350: `повозка кто` → `c` и `p`.
        EventTable.on(350, c -> {
            Entity by = c.entity(1);
            if (by == null || !(c.entity(0) instanceof org.bukkit.entity.Vehicle v)) {
                return "";
            }
            var event = new org.bukkit.event.vehicle.VehicleEntityCollisionEvent(v, by);
            return (c.call(event) ? "c" : "") + (event.isPickupCancelled() ? "p" : "");
        }, org.bukkit.event.vehicle.VehicleEntityCollisionEvent.getHandlerList());
        // 353: `куда что`.
        EventTable.on(353, c -> c.entity(0) instanceof org.bukkit.entity.ExperienceOrb to
                && c.entity(1) instanceof org.bukkit.entity.ExperienceOrb from
                && c.call(new com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent(to, from)) ? "c" : "",
                com.destroystokyo.paper.event.entity.ExperienceOrbMergeEvent.getHandlerList());
    }

    private static String vector(Vector v) {
        return v.getX() + " " + v.getY() + " " + v.getZ();
    }

    /**
     * {@code сущность причина обидчик сила dx dy dz vx vy vz}. Порядок Paper:
     * сначала устаревшее Bukkit-событие, потом событие Paper.
     */
    private static String knockback(EventTable.Ctx c) {
        if (!(c.entity(0) instanceof LivingEntity e)) {
            return "";
        }
        var cause = c.of(io.papermc.paper.event.entity.EntityKnockbackEvent.Cause.class, 1);
        Entity by = c.entity(2);
        double force = c.d(3);
        Vector add = new Vector(c.d(4), c.d(5), c.d(6));
        Vector velocity = new Vector(c.d(7), c.d(8), c.d(9));
        Vector total = velocity.clone().add(add);
        var legacyCause = org.bukkit.event.entity.EntityKnockbackEvent.KnockbackCause.valueOf(cause.name());
        org.bukkit.event.entity.EntityKnockbackEvent legacy = by == null
                ? new org.bukkit.event.entity.EntityKnockbackEvent(e, legacyCause, force, add, total)
                : new org.bukkit.event.entity.EntityKnockbackByEntityEvent(e, by, legacyCause, force, add, total);
        boolean cancelled = c.call(legacy);
        add = legacy.getFinalKnockback().clone().subtract(velocity);
        io.papermc.paper.event.entity.EntityKnockbackEvent event = by == null
                ? new io.papermc.paper.event.entity.EntityKnockbackEvent(e, cause, add)
                : new com.destroystokyo.paper.event.entity.EntityKnockbackByEntityEvent(
                        e, by, cause, (float) force, add);
        event.setCancelled(cancelled);
        return c.call(event) ? "c" : vector(event.getKnockback());
    }

    /** Строка на моба: {@code сущность fx fy fz fyaw fpitch tx ty tz tyaw tpitch}. */
    private static String move(EventTable.Ctx c) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < c.lines(); i++) {
            String[] f = c.line(i).split(" ");
            if (f.length == 11 && c.entity(f[0]) instanceof LivingEntity e) {
                Location from = location(c, f, 1);
                Location sent = location(c, f, 6);
                var event = new EntityMoveEvent(e, from, sent.clone());
                if (c.call(event)) {
                    out.append('c');
                } else if (!event.getTo().equals(sent)) {
                    Location to = event.getTo();
                    out.append(to.getX()).append(' ').append(to.getY()).append(' ').append(to.getZ());
                }
            }
            out.append('\n');
        }
        return out.toString();
    }

    private static Location location(EventTable.Ctx c, String[] f, int i) {
        return new Location(c.world(), Double.parseDouble(f[i]), Double.parseDouble(f[i + 1]),
                Double.parseDouble(f[i + 2]), Float.parseFloat(f[i + 3]), Float.parseFloat(f[i + 4]));
    }

    /** {@code яйцо игрок|- сколько} → {@code сколько вид}. */
    private static String egg(EventTable.Ctx c) {
        if (!(c.entity(0) instanceof org.bukkit.entity.Egg egg)) {
            return "";
        }
        int count = c.i(2);
        boolean hatching = count > 0;
        byte hatches = (byte) count;
        EntityType type = EntityType.CHICKEN;
        if (c.player(c.f(1)) instanceof Player p) {
            var thrown = new PlayerEggThrowEvent(p, egg, hatching, hatches, type);
            c.call(thrown);
            hatching = thrown.isHatching();
            hatches = thrown.getNumHatches();
            type = thrown.getHatchingType();
        }
        var hatch = new ThrownEggHatchEvent(egg, hatching, hatches, type);
        c.call(hatch);
        int result = hatch.isHatching() ? hatch.getNumHatches() : 0;
        return result + " " + hatch.getHatchingType().name().toLowerCase(java.util.Locale.ROOT);
    }

    /** {@code x y z}, стопка зелья, цели {@code сущность=сила;…} → цели после плагинов. */
    private static String splash(EventTable.Ctx c) {
        ItemStack item = c.stackOrAir(1);
        Map<LivingEntity, Double> affected = new LinkedHashMap<>();
        Map<LivingEntity, String> tokens = new java.util.IdentityHashMap<>();
        for (String part : c.line(2).split(";")) {
            int eq = part.indexOf('=');
            if (eq > 0 && c.entity(part.substring(0, eq)) instanceof LivingEntity e) {
                affected.put(e, Double.parseDouble(part.substring(eq + 1)));
                tokens.put(e, part.substring(0, eq));
            }
        }
        var event = new PotionSplashEvent(Potion.of(c, c.at(0), item), affected);
        if (c.call(event)) {
            return "c";
        }
        // Пустой ответ значил бы «без изменений»: точка с запятой — «никого».
        StringBuilder out = new StringBuilder(";");
        for (LivingEntity e : event.getAffectedEntities()) {
            String token = tokens.get(e);
            if (token != null) {
                out.append(token).append('=').append(event.getIntensity(e)).append(';');
            }
        }
        return out.toString();
    }

    /** Разбившееся зелье: самой сущности в мире уже нет. */
    public static final class Potion {
        private final org.bukkit.World world;
        private final Location at;
        private final ItemStack item;
        private final UUID id = UUID.randomUUID();

        private Potion(org.bukkit.World world, Location at, ItemStack item) {
            this.world = world;
            this.at = at;
            this.item = item;
        }

        static org.bukkit.entity.ThrownPotion of(EventTable.Ctx c, Location at, ItemStack item) {
            return (org.bukkit.entity.ThrownPotion) Stub.of(
                    org.bukkit.entity.ThrownPotion.class, new Potion(c.world(), at, item));
        }

        public ItemStack getItem() { return item.clone(); }

        public java.util.Collection<PotionEffect> getEffects() {
            List<PotionEffect> out = new ArrayList<>();
            if (item.getItemMeta() instanceof org.bukkit.inventory.meta.PotionMeta meta) {
                if (meta.getBasePotionType() != null) {
                    out.addAll(meta.getBasePotionType().getPotionEffects());
                }
                out.addAll(meta.getCustomEffects());
            }
            return out;
        }

        public Location getLocation() { return at.clone(); }

        public org.bukkit.World getWorld() { return world; }

        public EntityType getType() { return EntityType.SPLASH_POTION; }

        public UUID getUniqueId() { return id; }
    }

    /** Токен в первой строке, затем тройки {@code СЛОТ / было / стало}. */
    private static String equipment(EventTable.Ctx c) {
        if (!(c.entity(0) instanceof LivingEntity e)) {
            return "";
        }
        Map<EquipmentSlot, EntityEquipmentChangedEvent.EquipmentChange> changes = new LinkedHashMap<>();
        for (int i = 1; i + 2 < c.lines(); i += 3) {
            ItemStack old = c.stackOrAir(i + 1);
            ItemStack now = c.stackOrAir(i + 2);
            changes.put(EquipmentSlot.valueOf(c.line(i)), new EntityEquipmentChangedEvent.EquipmentChange() {
                @Override
                public ItemStack oldItem() { return old.clone(); }

                @Override
                public ItemStack newItem() { return now.clone(); }
            });
        }
        c.call(new EntityEquipmentChangedEvent(e, changes));
        return "";
    }

    /** {@code x y z yaw pitch мир}. */
    private static String place(Location l) {
        return l.getX() + " " + l.getY() + " " + l.getZ() + " " + l.getYaw() + " " + l.getPitch() + " "
                + WorldImpl.of(l.getWorld()).dim;
    }
}
