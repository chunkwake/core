package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.Sound;
import org.bukkit.SoundCategory;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.Entity;
import org.bukkit.entity.Pose;
import org.bukkit.entity.SpawnCategory;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.Permission;
import org.bukkit.permissions.PermissionAttachment;
import org.bukkit.permissions.PermissionAttachmentInfo;
import org.bukkit.plugin.Plugin;
import org.bukkit.util.BoundingBox;

/** Методы, общие для всех сущностей, кроме игроков. */
final class EntityFacet extends Facet implements EntityExtras {
    /** Права сущностей: живут, пока жив сервер, как {@code PermissibleBase} Paper. */
    private static final Map<String, PermissibleBase> PERMS = new ConcurrentHashMap<>();

    EntityFacet(Ctx c) {
        super(c);
    }

    private Entity self() {
        return c.api.get();
    }

    public Entity me() { return self(); }

    public Entity copy() { return copy(self().getLocation()); }

    public Entity.Spigot spigot() { return new Spigot(); }

    /** {@code Entity.spigot()}: текстов сущность не читает. */
    static final class Spigot extends Entity.Spigot {
        @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent component) { }
        @Override public void sendMessage(net.md_5.bungee.api.chat.BaseComponent... components) { }
        @Override public void sendMessage(UUID sender, net.md_5.bungee.api.chat.BaseComponent component) { }
        @Override public void sendMessage(UUID sender, net.md_5.bungee.api.chat.BaseComponent... components) { }
    }

    public boolean isVisibleByDefault() { return !Bridge.server.hiddenByDefault.contains(c.id); }

    public void setVisibleByDefault(boolean visible) {
        PlayerImpl.visibleByDefault(Bridge.server, self(), visible);
    }

    // --- копия и снимок ---

    public org.bukkit.entity.EntitySnapshot createSnapshot() {
        return new SnapshotImpl(self().getType(), nbt.read()).api;
    }

    public String getAsString() { return createSnapshot().getAsString(); }
    public Entity copy(Location to) { return createSnapshot().createEntity(to); }

    // --- транспорт и пассажиры ---

    private String[] rel() {
        String r = c.world().request("entity rel " + c.id);
        return (r.isEmpty() ? "-\n" : r).split("\n", -1);
    }

    public Entity getVehicle() {
        String v = rel()[0].trim();
        return v.equals("-") || v.isEmpty() ? null : resolve(c.world(), Integer.parseInt(v));
    }

    public List<Entity> getPassengers() {
        String[] r = rel();
        List<Entity> out = new ArrayList<>();
        if (r.length > 1) {
            for (String id : r[1].trim().split(" ")) {
                if (!id.isEmpty()) {
                    Entity e = resolve(c.world(), Integer.parseInt(id));
                    if (e != null) {
                        out.add(e);
                    }
                }
            }
        }
        return out;
    }

    public Entity getPassenger() {
        List<Entity> all = getPassengers();
        return all.isEmpty() ? null : all.get(0);
    }

    public boolean isEmpty() {
        return getPassengers().isEmpty();
    }

    public boolean isInsideVehicle() {
        return getVehicle() != null;
    }

    public boolean addPassenger(Entity passenger) {
        if (passenger == null || passenger.getEntityId() == c.id) {
            throw new IllegalArgumentException("Passenger cannot be null or self");
        }
        return "1".equals(request("entity ride " + passenger.getEntityId() + " " + c.id));
    }

    public boolean setPassenger(Entity passenger) {
        eject();
        return addPassenger(passenger);
    }

    public boolean removePassenger(Entity passenger) {
        if (passenger == null) {
            throw new IllegalArgumentException("Passenger cannot be null");
        }
        return "1".equals(request("entity unride " + passenger.getEntityId()));
    }

    public boolean eject() {
        boolean any = false;
        for (Entity p : getPassengers()) {
            any |= removePassenger(p);
        }
        return any;
    }

    public boolean leaveVehicle() {
        return "1".equals(request("entity unride " + c.id));
    }

    // --- положение ---

    public double getX() { return self().getLocation().getX(); }
    public double getY() { return self().getLocation().getY(); }
    public double getZ() { return self().getLocation().getZ(); }
    public float getYaw() { return self().getLocation().getYaw(); }
    public float getPitch() { return self().getLocation().getPitch(); }

    /** Для мобов есть свой {@code teleport} в impl; сюда попадают остальные. */
    /** Мир сущностей, сменивших его (портал, телепорт): обёртки помнят прежний. */
    static final java.util.Map<Integer, WorldImpl> MOVED = new java.util.concurrent.ConcurrentHashMap<>();

    static WorldImpl worldOf(int id, WorldImpl made) {
        return MOVED.isEmpty() ? made : MOVED.getOrDefault(id, made);
    }

    /** Телепорт в другой мир; {@code false} — мир тот же или сущности нет. */
    static boolean travel(WorldImpl world, int id, Location to) {
        WorldImpl target = to.getWorld() == null ? null : WorldImpl.of(to.getWorld());
        return target != null && world.request("mob travel " + id + " " + target.dim + " " + to.getX() + " "
                + to.getY() + " " + to.getZ() + " " + to.getYaw() + " " + to.getPitch()).trim().equals("1");
    }

    private boolean elsewhere(Location to) {
        return to.getWorld() != null && to.getWorld() != self().getWorld();
    }

    public boolean teleport(Location to) {
        if (to == null) {
            throw new IllegalArgumentException("Location cannot be null");
        }
        if (elsewhere(to)) {
            return travel(c.world(), c.id, to);
        }
        return nbt.write("Pos", List.of(to.getX(), to.getY(), to.getZ()));
    }

    public boolean teleport(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) {
        return self().teleport(to);
    }

    public boolean teleport(Location to, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause,
            io.papermc.paper.entity.TeleportFlag... flags) {
        return self().teleport(to);
    }

    public boolean teleport(Entity target) {
        return self().teleport(target.getLocation());
    }

    public boolean teleport(Entity target, org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause) {
        return self().teleport(target.getLocation());
    }

    public CompletableFuture<Boolean> teleportAsync(Location to,
            org.bukkit.event.player.PlayerTeleportEvent.TeleportCause cause,
            io.papermc.paper.entity.TeleportFlag... flags) {
        return WorldImpl.whenLoaded(to, () -> self().teleport(to));
    }

    public void setRotation(float yaw, float pitch) {
        nbt.write("cw.yaw", Location.normalizeYaw(yaw), "cw.head_yaw", Location.normalizeYaw(yaw),
                "cw.pitch", Location.normalizePitch(pitch));
    }

    public void setRotation(io.papermc.paper.math.Angle yaw, io.papermc.paper.math.Angle pitch) {
        setRotation(yaw.relative() ? getYaw() + yaw.degrees() : yaw.degrees(),
                pitch.relative() ? getPitch() + pitch.degrees() : pitch.degrees());
    }

    /** {@code Entity.lookAt}: поворот из своей позиции (или глаз) на точку. */
    static float[] facing(double dx, double dy, double dz) {
        float yaw = (float) Math.toDegrees(Math.atan2(dz, dx)) - 90f;
        float pitch = (float) -Math.toDegrees(Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)));
        return new float[] {Location.normalizeYaw(yaw), Location.normalizePitch(pitch)};
    }

    public void lookAt(double x, double y, double z, io.papermc.paper.entity.LookAnchor anchor) {
        Location from = anchor == io.papermc.paper.entity.LookAnchor.EYES && self() instanceof org.bukkit.entity.LivingEntity l
                ? l.getEyeLocation() : self().getLocation();
        float[] r = facing(x - from.getX(), y - from.getY(), z - from.getZ());
        setRotation(r[0], r[1]);
    }

    public BlockFace getFacing() {
        return face(getYaw());
    }

    static BlockFace face(float yaw) {
        BlockFace[] faces = {BlockFace.SOUTH, BlockFace.WEST, BlockFace.NORTH, BlockFace.EAST};
        return faces[Math.floorMod((int) Math.floor(yaw / 90.0 + 0.5), 4)];
    }

    // --- размеры ---

    public double getWidth() {
        Map<String, Object> t = nbt.read();
        return t.containsKey("cw.width") ? EntityNbt.num(t, "cw.width", 0) : size()[0];
    }

    public double getHeight() {
        Map<String, Object> t = nbt.read();
        return t.containsKey("cw.height") ? EntityNbt.num(t, "cw.height", 0) : size()[1];
    }

    /** Размеры немобовых сущностей из {@code EntityType.Builder.sized}. */
    private double[] size() {
        var cls = self();
        if (cls instanceof org.bukkit.entity.ArmorStand a) {
            if (a.isMarker()) {
                return new double[] {0, 0};
            }
            return a.isSmall() ? new double[] {0.25, 0.9875} : new double[] {0.5, 1.975};
        }
        if (cls instanceof org.bukkit.entity.Item) return new double[] {0.25, 0.25};
        if (cls instanceof org.bukkit.entity.AbstractArrow) return new double[] {0.5, 0.5};
        if (cls instanceof org.bukkit.entity.TNTPrimed) return new double[] {0.98, 0.98};
        if (cls instanceof org.bukkit.entity.FallingBlock) return new double[] {0.98, 0.98};
        if (cls instanceof org.bukkit.entity.ExperienceOrb) return new double[] {0.5, 0.5};
        if (cls instanceof org.bukkit.entity.Minecart) return new double[] {0.98, 0.7};
        if (cls instanceof org.bukkit.entity.Boat) return new double[] {1.375, 0.5625};
        if (cls instanceof org.bukkit.entity.Villager) return new double[] {0.6, 1.95};
        if (cls instanceof org.bukkit.entity.EnderSignal) return new double[] {0.25, 0.25};
        if (cls instanceof org.bukkit.entity.AreaEffectCloud a) return new double[] {a.getRadius() * 2, 0.5};
        return new double[] {0.25, 0.25};
    }

    public BoundingBox getBoundingBox() {
        Location l = self().getLocation();
        double half = getWidth() / 2;
        return new BoundingBox(l.getX() - half, l.getY(), l.getZ() - half,
                l.getX() + half, l.getY() + getHeight(), l.getZ() + half);
    }

    public List<Entity> getNearbyEntities(double x, double y, double z) {
        List<Entity> out = new ArrayList<>();
        BoundingBox box = getBoundingBox().expand(x, y, z);
        for (Entity e : c.world().api.getNearbyEntities(self().getLocation(),
                box.getWidthX() / 2, box.getHeight(), box.getWidthZ() / 2)) {
            if (e.getEntityId() != c.id && box.contains(e.getLocation().toVector())) {
                out.add(e);
            }
        }
        return out;
    }

    // --- откуда взялась и что вокруг ---

    /** {@code Paper.SpawnReason}: хранится вместе с мобом. */
    public org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason getEntitySpawnReason() {
        String reason = nbt.s("Paper.SpawnReason");
        try {
            return org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.valueOf(reason);
        } catch (IllegalArgumentException | NullPointerException e) {
            return org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.DEFAULT;
        }
    }
    public boolean fromMobSpawner() {
        return getEntitySpawnReason() == org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.SPAWNER;
    }

    public boolean isInWater() { return inFluid(self(), org.bukkit.Material.WATER); }
    public boolean isInLava() { return inFluid(self(), org.bukkit.Material.LAVA); }
    public boolean isInRain() { return inRain(self()); }
    public boolean isInWaterOrRain() { return self().isInWater() || isInRain(); }
    public boolean isInWaterOrBubbleColumn() { return self().isInWater(); }
    public boolean isInWaterOrRainOrBubbleColumn() { return isInWaterOrRain(); }

    /** Касается ли сущность жидкости: клетки её коробки, уровень над ногами. */
    static boolean inFluid(Entity e, org.bukkit.Material fluid) {
        BoundingBox box = e.getBoundingBox();
        org.bukkit.World w = e.getWorld();
        for (int x = (int) Math.floor(box.getMinX()); x < Math.ceil(box.getMaxX()); x++) {
            for (int z = (int) Math.floor(box.getMinZ()); z < Math.ceil(box.getMaxZ()); z++) {
                for (int y = (int) Math.floor(box.getMinY()); y < Math.ceil(box.getMaxY()); y++) {
                    if (w.isChunkLoaded(x >> 4, z >> 4) && w.getBlockAt(x, y, z).getType() == fluid) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    /** {@code Entity.isInRain}: дождь в ногах или у макушки. */
    static boolean inRain(Entity e) {
        Location l = e.getLocation();
        org.bukkit.World w = l.getWorld();
        if (!w.hasStorm()) {
            return false;
        }
        for (double y : new double[] {l.getY(), l.getY() + e.getHeight()}) {
            int bx = l.getBlockX();
            int by = (int) Math.floor(y);
            int bz = l.getBlockZ();
            if (w.getHighestBlockYAt(bx, bz) < by
                    && w.getBlockAt(bx, by, bz).getTemperature() >= 0.15) {
                return true;
            }
        }
        return false;
    }

    /** Игроки, которым сущность видна: в её мире и в дальности слежения. */
    public Set<org.bukkit.entity.Player> getTrackedBy() {
        Set<org.bukkit.entity.Player> out = new java.util.HashSet<>();
        for (org.bukkit.entity.Player p : c.world().api.getPlayers()) {
            if (isTrackedBy(p)) {
                out.add(p);
            }
        }
        return out;
    }
    public Set<org.bukkit.entity.Player> getTrackedPlayers() { return getTrackedBy(); }

    public boolean isTrackedBy(org.bukkit.entity.Player player) {
        return tracks(player, self());
    }

    static boolean tracks(org.bukkit.entity.Player viewer, Entity e) {
        if (viewer.getUniqueId().equals(e.getUniqueId()) || viewer.getWorld() != e.getWorld() || !viewer.canSee(e)) {
            return false;
        }
        Location a = viewer.getLocation();
        Location b = e.getLocation();
        double range = Math.min(range(e), viewer.getViewDistance() * 16);
        double dx = a.getX() - b.getX();
        double dz = a.getZ() - b.getZ();
        return dx * dx + dz * dz <= range * range;
    }

    /** {@code EntityType.clientTrackingRange} в блоках. */
    private static int range(Entity e) {
        return 16 * switch (e.getType()) {
            case PLAYER -> 32;
            case ENDER_DRAGON, WITHER, GHAST, ITEM_FRAME, GLOW_ITEM_FRAME, PAINTING, ARMOR_STAND, HAPPY_GHAST,
                    BLOCK_DISPLAY, ITEM_DISPLAY, TEXT_DISPLAY, INTERACTION, LEASH_KNOT, SHULKER, TNT, FALLING_BLOCK,
                    COD, SALMON, PUFFERFISH, TROPICAL_FISH, EVOKER, VEX, ILLUSIONER -> 10;
            case ITEM, EXPERIENCE_ORB -> 6;
            case ARROW, SPECTRAL_ARROW, TRIDENT, SNOWBALL, EGG, ENDER_PEARL, EYE_OF_ENDER, FIREWORK_ROCKET, FIREBALL,
                    SMALL_FIREBALL, WIND_CHARGE, SPLASH_POTION, LINGERING_POTION, EXPERIENCE_BOTTLE -> 4;
            case END_CRYSTAL -> 16;
            default -> e instanceof org.bukkit.entity.Monster || e instanceof org.bukkit.entity.Vehicle ? 8 : 10;
        };
    }

    // --- огонь, холод, жизнь ---

    public int getFireTicks() { return nbt.i("Fire"); }
    public void setFireTicks(int ticks) { nbt.write("Fire", ticks); }
    public int getMaxFireTicks() { return 0; }
    public int getFreezeTicks() { return nbt.i("TicksFrozen"); }
    public void setFreezeTicks(int ticks) {
        if (ticks < 0) {
            throw new IllegalArgumentException("Freeze ticks cannot be less than 0");
        }
        nbt.write("TicksFrozen", ticks);
    }
    public int getMaxFreezeTicks() { return 140; }
    public boolean isFrozen() { return getFreezeTicks() >= getMaxFreezeTicks(); }
    public boolean isInWorld() { return self().isValid(); }

    public void playEffect(org.bukkit.EntityEffect effect) {
        if (effect == null) {
            throw new IllegalArgumentException("Type cannot be null");
        }
        request("entity status " + c.id + " " + (effect.getData() & 0xff));
    }

    // --- звуки и категории ---

    public SoundCategory getSoundCategory() {
        return self() instanceof org.bukkit.entity.Enemy ? SoundCategory.HOSTILE : SoundCategory.NEUTRAL;
    }

    public Sound getSwimSound() {
        return self() instanceof org.bukkit.entity.Enemy ? Sound.ENTITY_HOSTILE_SWIM : Sound.ENTITY_GENERIC_SWIM;
    }

    public Sound getSwimSplashSound() {
        return self() instanceof org.bukkit.entity.Enemy ? Sound.ENTITY_HOSTILE_SPLASH : Sound.ENTITY_GENERIC_SPLASH;
    }

    public Sound getSwimHighSpeedSplashSound() {
        return getSwimSplashSound();
    }

    /** {@code CraftSpawnCategory}: категория вида из {@code MobCategory}. */
    public SpawnCategory getSpawnCategory() {
        return category(self());
    }

    static SpawnCategory category(Entity e) {
        if (e instanceof org.bukkit.entity.Axolotl) return SpawnCategory.AXOLOTL;
        if (e instanceof org.bukkit.entity.GlowSquid) return SpawnCategory.WATER_UNDERGROUND_CREATURE;
        if (e instanceof org.bukkit.entity.Ambient) return SpawnCategory.AMBIENT;
        if (e instanceof org.bukkit.entity.Fish) return SpawnCategory.WATER_AMBIENT;
        if (e instanceof org.bukkit.entity.Squid || e instanceof org.bukkit.entity.Dolphin) return SpawnCategory.WATER_ANIMAL;
        if (e instanceof org.bukkit.entity.Enemy) return SpawnCategory.MONSTER;
        if (e instanceof org.bukkit.entity.Animals) return SpawnCategory.ANIMAL;
        return SpawnCategory.MISC;
    }

    public String getScoreboardEntryName() { return self().getUniqueId().toString(); }

    public Pose getPose() {
        Map<String, Object> t = nbt.read();
        int pose = (int) EntityNbt.num(t, "cw.pose", 0);
        return pose >= 0 && pose < Pose.values().length ? Pose.values()[pose] : Pose.STANDING;
    }

    public boolean isSneaking() {
        return (EntityExtras.number(c.world().request("entity posture " + c.id).trim()) & 2) != 0
                || getPose() == Pose.SNEAKING;
    }

    public void setSneaking(boolean sneaking) {
        c.world().request("entity posture " + c.id + " 2 " + (sneaking ? 1 : 0));
    }

    public Component name() {
        Component custom = customName();
        return custom != null ? custom : Component.translatable(self().getType().translationKey());
    }

    private volatile io.papermc.paper.threadedregions.scheduler.EntityScheduler scheduler;

    public io.papermc.paper.threadedregions.scheduler.EntityScheduler getScheduler() {
        if (scheduler == null) {
            scheduler = Bridge.server.folia().entity(() -> !self().isValid());
        }
        return scheduler;
    }

    /** {@code CraftEntity.sendMessage} у не-игрока ничего не делает. */
    public void sendMessage(String message) {}
    public void sendMessage(String... messages) {}
    public void sendMessage(UUID sender, String message) {}
    public void sendMessage(UUID sender, String... messages) {}

    // --- метки (`/tag`) ---

    private String ent(String op) {
        return c.world().request("ent " + self().getUniqueId() + " " + op).trim();
    }

    // --- общие поля Entity: порядок цифр как в `shared.rs` ---

    private static final int NAME_VISIBLE = 0, GLOWING = 1, SILENT = 2, NO_GRAVITY = 3,
            INVULNERABLE = 4, VISUAL_FIRE = 5, INVISIBLE = 6, TRANSIENT = 7;

    private boolean shared(int digit) {
        String reply = ent("shared");
        return reply.length() > digit && reply.charAt(digit) == '1';
    }

    private void shared(String field, boolean on) {
        ent("shared " + field + (on ? " 1" : " 0"));
    }

    public Component customName() {
        String reply = ent("shared");
        int nl = reply.indexOf('\n');
        return nl < 0 ? null
                : net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson()
                        .deserialize(reply.substring(nl + 1));
    }

    public void customName(Component name) {
        ent("shared name " + (name == null ? "-"
                : net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().serialize(name)));
    }

    public String getCustomName() {
        Component name = customName();
        return name == null ? null : LEGACY.serialize(name);
    }

    /** {@code CraftEntity.setCustomName}: длиннее 256 обрезается, пустое снимает имя. */
    public void setCustomName(String name) {
        if (name == null || name.isEmpty()) {
            customName((Component) null);
            return;
        }
        customName(LEGACY.deserialize(name.length() > 256 ? name.substring(0, 256) : name));
    }

    private static final net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer LEGACY =
            net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.builder()
                    .character('\u00a7').hexColors().useUnusualXRepeatedCharacterHexFormat().build();

    public boolean isCustomNameVisible() { return shared(NAME_VISIBLE); }
    public void setCustomNameVisible(boolean v) { shared("visible", v); }
    public boolean isGlowing() { return shared(GLOWING); }
    public void setGlowing(boolean v) { shared("glowing", v); }
    public boolean isSilent() { return shared(SILENT); }
    public void setSilent(boolean v) { shared("silent", v); }
    public boolean hasGravity() { return !shared(NO_GRAVITY); }
    public void setGravity(boolean v) { shared("nogravity", !v); }
    public boolean isMarkedInvulnerable() { return shared(INVULNERABLE); }
    public boolean isInvulnerable() { return shared(INVULNERABLE); }
    public void setInvulnerable(boolean v) { shared("invulnerable", v); }
    public boolean isInvisible() { return shared(INVISIBLE); }
    public void setInvisible(boolean v) { shared("invisible", v); }
    public boolean isPersistent() { return !shared(TRANSIENT); }
    public void setPersistent(boolean v) { shared("transient", !v); }
    public boolean isVisualFire() { return shared(VISUAL_FIRE); }
    public void setVisualFire(boolean v) { shared("visualfire", v); }
    public net.kyori.adventure.util.TriState getVisualFire() {
        return isVisualFire() ? net.kyori.adventure.util.TriState.TRUE : net.kyori.adventure.util.TriState.NOT_SET;
    }
    public void setVisualFire(net.kyori.adventure.util.TriState v) {
        setVisualFire(java.util.Objects.requireNonNull(v, "fire cannot be null")
                == net.kyori.adventure.util.TriState.TRUE);
    }

    /** {@code Entity.getDefaultGravity} видов, которые падают сами. */
    public double getDefaultGravity() {
        Entity e = self();
        if (e instanceof org.bukkit.entity.LivingEntity) return 0.08;
        if (e instanceof org.bukkit.entity.AbstractArrow) return 0.05;
        if (e instanceof org.bukkit.entity.Item || e instanceof org.bukkit.entity.TNTPrimed
                || e instanceof org.bukkit.entity.FallingBlock || e instanceof org.bukkit.entity.Minecart
                || e instanceof org.bukkit.entity.Boat) return 0.04;
        if (e instanceof org.bukkit.entity.ExperienceOrb
                || e instanceof org.bukkit.entity.ThrowableProjectile) return 0.03;
        return 0;
    }

    public double getGravity() { return hasGravity() ? getDefaultGravity() : 0; }

    public Component teamDisplayName() {
        Component name = self().name();
        org.bukkit.scoreboard.Team team = Bridge.server.api.getScoreboardManager().getMainScoreboard()
                .getEntryTeam(getScoreboardEntryName());
        if (team == null) {
            return name;
        }
        name = Component.empty().append(team.prefix()).append(name).append(team.suffix());
        return team.hasColor() ? name.colorIfAbsent(team.color()) : name;
    }

    /** Имя вида по-английски, как в {@code en_us.json}. */
    static String typeName(String key) {
        String path = key.substring(key.indexOf(':') + 1);
        switch (path) {
            case "tnt": return "Primed TNT";
            case "tnt_minecart": return "Minecart with TNT";
            case "spawner_minecart": return "Minecart with Monster Spawner";
            case "eye_of_ender": return "Eye of Ender";
            case "egg", "ender_pearl": path = "thrown_" + path; break;
            case "experience_bottle": return "Thrown Bottle o' Enchanting";
            default: break;
        }
        if (path.endsWith("_minecart")) {
            return "Minecart with " + typeName(path.substring(0, path.length() - "_minecart".length()));
        }
        for (String boat : new String[] {"boat", "raft"}) {
            if (path.endsWith("_chest_" + boat)) {
                return typeName(path.replace("_chest_", "_")) + " with Chest";
            }
        }
        StringBuilder out = new StringBuilder();
        for (String word : path.split("_")) {
            out.append(out.isEmpty() ? "" : " ").append(Character.toUpperCase(word.charAt(0)))
                    .append(word, 1, word.length());
        }
        return out.toString();
    }

    public String getName() {
        String custom = getCustomName();
        return custom != null ? custom : typeName(self().getType().getKey().getKey());
    }

    // --- PDC (`BukkitValues`): одно хранилище на все обёртки сущности ---

    private static final com.google.common.cache.Cache<UUID, PdcImpl> PDC =
            com.google.common.cache.CacheBuilder.newBuilder().weakValues().build();
    /**
     * Недавно записанные метки держатся и без обёртки: стрела исчезает из мира
     * раньше, чем плагин получит её попадание, и спросить ядро уже не о чём.
     */
    private static final com.google.common.cache.Cache<UUID, PdcImpl> WRITTEN =
            com.google.common.cache.CacheBuilder.newBuilder().maximumSize(4096)
                    .expireAfterAccess(java.time.Duration.ofMinutes(1)).build();
    /** Держит запись кэша, пока жива обёртка. */
    private volatile PdcImpl pdc;

    public org.bukkit.persistence.PersistentDataContainer getPersistentDataContainer() {
        PdcImpl own = pdc;
        if (own == null) {
            UUID id = self().getUniqueId();
            try {
                own = PDC.get(id, () -> {
                    Map<String, Object> tags = new java.util.LinkedHashMap<>();
                    String json = ent("pdc");
                    if (!json.isEmpty()) {
                        tags.putAll(PdcImpl.Nbt.decode(
                                com.google.gson.JsonParser.parseString(json).getAsJsonObject()));
                    }
                    var world = c.world();
                    return new PdcImpl(tags, t -> {
                        PdcImpl live = PDC.getIfPresent(id);
                        if (live != null) {
                            WRITTEN.put(id, live);
                        }
                        world.request("ent " + id + " pdc " + PdcImpl.Nbt.encode(t));
                    });
                });
            } catch (java.util.concurrent.ExecutionException e) {
                throw new IllegalStateException(e.getCause());
            }
            pdc = own;
        }
        return own.api;
    }

    public Set<String> getScoreboardTags() {
        String reply = ent("tags");
        return reply.isEmpty() ? Set.of()
                : java.util.Collections.unmodifiableSet(new java.util.LinkedHashSet<>(List.of(reply.split("\n"))));
    }

    public boolean addScoreboardTag(String tag) { return ent("addtag " + tag).equals("1"); }
    public boolean removeScoreboardTag(String tag) { return ent("deltag " + tag).equals("1"); }

    public org.bukkit.event.entity.EntityDamageEvent getLastDamageCause() {
        return DamageEvents.last(self().getUniqueId());
    }

    public void setLastDamageCause(org.bukkit.event.entity.EntityDamageEvent event) {
        DamageEvents.remember(self().getUniqueId(), event);
    }

    public void setMetadata(String key, org.bukkit.metadata.MetadataValue value) {
        Bridge.server.metadata().entities.setMetadata(self(), key, value);
    }
    public List<org.bukkit.metadata.MetadataValue> getMetadata(String key) {
        return Bridge.server.metadata().entities.getMetadata(self(), key);
    }
    public boolean hasMetadata(String key) {
        return Bridge.server.metadata().entities.hasMetadata(self(), key);
    }
    public void removeMetadata(String key, Plugin owner) {
        Bridge.server.metadata().entities.removeMetadata(self(), key, owner);
    }

    // --- права: PermissibleBase без op, как у CraftEntity ---

    private PermissibleBase perms() {
        return PERMS.computeIfAbsent(self().getUniqueId().toString(), k -> new PermissibleBase(
                new org.bukkit.permissions.ServerOperator() {
                    private boolean op;
                    @Override public boolean isOp() { return op; }
                    @Override public void setOp(boolean value) { op = value; }
                }));
    }

    public boolean isOp() { return perms().isOp(); }
    public void setOp(boolean value) { perms().setOp(value); }
    public boolean isPermissionSet(String name) { return perms().isPermissionSet(name); }
    public boolean isPermissionSet(Permission perm) { return perms().isPermissionSet(perm); }
    public boolean hasPermission(String name) { return perms().hasPermission(name); }
    public boolean hasPermission(Permission perm) { return perms().hasPermission(perm); }
    public PermissionAttachment addAttachment(Plugin plugin, String name, boolean value) {
        return perms().addAttachment(plugin, name, value);
    }
    public PermissionAttachment addAttachment(Plugin plugin) { return perms().addAttachment(plugin); }
    public PermissionAttachment addAttachment(Plugin plugin, String name, boolean value, int ticks) {
        return perms().addAttachment(plugin, name, value, ticks);
    }
    public PermissionAttachment addAttachment(Plugin plugin, int ticks) { return perms().addAttachment(plugin, ticks); }
    public void removeAttachment(PermissionAttachment attachment) { perms().removeAttachment(attachment); }
    public void recalculatePermissions() { perms().recalculatePermissions(); }
    public Set<PermissionAttachmentInfo> getEffectivePermissions() { return perms().getEffectivePermissions(); }
}
