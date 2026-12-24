package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.EnumMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.NamespacedKey;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.damage.DamageSource;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Projectile;
import org.bukkit.event.entity.EntityDamageByBlockEvent;
import org.bukkit.event.entity.EntityDamageByEntityEvent;
import org.bukkit.event.entity.EntityDamageEvent;
import org.bukkit.event.entity.EntityDamageEvent.DamageCause;
import org.bukkit.event.entity.EntityDamageEvent.DamageModifier;
import org.bukkit.event.entity.EntityDeathEvent;
import org.bukkit.event.entity.EntityShootBowEvent;
import org.bukkit.event.entity.PlayerDeathEvent;
import org.bukkit.event.entity.ProjectileHitEvent;
import org.bukkit.event.entity.ProjectileLaunchEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

/** Урон, смерть мобов и снаряды: {@code CraftEventFactory} для этих событий. */
final class DamageEvents {
    /** Сколько последних причин урона помнить ({@code Entity#getLastDamageCause}). */
    private static final int REMEMBER = 1024;

    private static final Map<UUID, EntityDamageEvent> LAST =
            new LinkedHashMap<>(16, 0.75f, true) {
                @Override
                protected boolean removeEldestEntry(Map.Entry<UUID, EntityDamageEvent> eldest) {
                    return size() > REMEMBER;
                }
            };

    /** Слагаемые урона в порядке полей аргумента; {@code BASE} — первое. */
    private static final DamageModifier[] PARTS = modifiers(
            "BASE", "BLOCKING", "HARD_HAT", "ARMOR", "RESISTANCE", "MAGIC", "ABSORPTION");

    private DamageEvents() {}

    static EntityDamageEvent last(UUID id) {
        synchronized (LAST) {
            return LAST.get(id);
        }
    }

    static void remember(UUID id, EntityDamageEvent e) {
        synchronized (LAST) {
            if (e == null) {
                LAST.remove(id);
            } else {
                LAST.put(id, e);
            }
        }
    }

    /** Источник урона для {@code damage(amount, source)}: {@code  P uuid имя}, {@code M uuid вид}, {@code E id вид}. */
    static String blame(Entity source) {
        if (source == null) {
            return "";
        }
        if (source instanceof org.bukkit.entity.Player p) {
            return " P " + p.getUniqueId() + " " + p.getName();
        }
        String kind = source.getType().getKey().asString();
        return source instanceof LivingEntity
                ? " M " + source.getUniqueId() + " " + kind : " E " + source.getEntityId() + " " + kind;
    }

    /** То же для готового {@link DamageSource}: тип и виновник. */
    static String blame(DamageSource source) {
        java.util.Objects.requireNonNull(source, "damageSource cannot be null");
        Entity by = source.getCausingEntity() != null ? source.getCausingEntity() : source.getDirectEntity();
        return " S " + source.getDamageType().getKey() + blame(by);
    }

    static void register() {
        // Причину урона плагин спрашивает и в событии смерти.
        var damage = EntityDamageEvent.getHandlerList();
        EventTable.on(Bridge.EVENT_DAMAGE, c -> {
            var p = c.player();
            return p == null ? "" : damage(c, p, 0);
        }, damage, PlayerDeathEvent.getHandlerList(), EntityDeathEvent.getHandlerList());
        EventTable.on(Bridge.EVENT_MOB_DAMAGE, c -> {
            Entity e = c.entity(0);
            return e == null ? "" : damage(c, e, 1);
        }, damage, EntityDeathEvent.getHandlerList());
        EventTable.on(Bridge.EVENT_MOB_DEATH, DamageEvents::death, EntityDeathEvent.getHandlerList());
        EventTable.on(Bridge.EVENT_SHOOT_BOW, DamageEvents::shootBow, EntityShootBowEvent.getHandlerList());
        EventTable.on(Bridge.EVENT_PROJECTILE_LAUNCH, c -> c.entity(0) instanceof Projectile shot
                ? c.cancel(new ProjectileLaunchEvent(shot)) : "", ProjectileLaunchEvent.getHandlerList());
        EventTable.on(Bridge.EVENT_PROJECTILE_HIT, DamageEvents::hit, ProjectileHitEvent.getHandlerList());
    }

    /** Имена разбираются один раз: {@code DamageModifier} помечен к удалению. */
    private static DamageModifier[] modifiers(String... names) {
        DamageModifier[] out = new DamageModifier[names.length];
        for (int i = 0; i < names.length; i++) {
            out[i] = DamageModifier.valueOf(names[i]);
        }
        return out;
    }

    /**
     * Строка {@code at}: {@code ПРИЧИНА тип урон щит шлем броня сопротивление чары поглощение крит};
     * затем строками — задевшая сущность и виновник. Ответ: {@code c} или
     * {@code d урон} (до поглощения).
     */
    private static String damage(EventTable.Ctx c, Entity victim, int at) {
        String[] f = c.line(at).split(" ");
        DamageCause cause = DamageCause.valueOf(f[0]);
        Entity direct = c.entity(c.line(at + 1));
        Entity causing = c.entity(c.line(at + 2));
        double base = Double.parseDouble(f[2]);
        Map<DamageModifier, Double> parts = new EnumMap<>(DamageModifier.class);
        Map<DamageModifier, com.google.common.base.Function<? super Double, Double>> scale =
                new EnumMap<>(DamageModifier.class);
        for (int i = 0; i < PARTS.length; i++) {
            double part = Double.parseDouble(f[2 + i]);
            // `setDamage(x)` пересчитывает защиту: доля от исходного удара.
            double share = i == 0 ? 1 : base == 0 ? 0 : part / base;
            boolean absorbed = i == PARTS.length - 1;
            parts.put(PARTS[i], part);
            scale.put(PARTS[i], absorbed ? d -> Math.max(part, d * share) : d -> d * share);
        }
        DamageSource source = source(f[1], causing, direct, victim);
        EntityDamageEvent e;
        if (direct != null) {
            e = new EntityDamageByEntityEvent(direct, victim, cause, source, parts, scale, f[9].equals("1"));
        } else if (byBlock(cause)) {
            Block block = culprit(victim, cause);
            e = new EntityDamageByBlockEvent(block, block == null ? null : block.getState(), victim, cause,
                    source, parts, scale);
        } else {
            e = new EntityDamageEvent(victim, cause, source, parts, scale);
        }
        boolean cancelled = c.call(e);
        if (!cancelled) {
            remember(victim.getUniqueId(), e);
        }
        return cancelled ? "c" : "d " + (float) (e.getFinalDamage() - e.getDamage(PARTS[PARTS.length - 1]));
    }

    private static DamageSource source(String type, Entity causing, Entity direct, Entity victim) {
        var key = org.bukkit.Registry.DAMAGE_TYPE.get(NamespacedKey.fromString(type));
        if (key == null) {
            key = org.bukkit.damage.DamageType.GENERIC;
        }
        return Stub.of(DamageSource.class, new Events.SourceImpl(key, causing, direct,
                direct == null ? null : direct == causing ? direct.getLocation() : victim.getLocation()));
    }

    private static boolean byBlock(DamageCause cause) {
        return switch (cause) {
            case CONTACT, LAVA, HOT_FLOOR, CAMPFIRE, BLOCK_EXPLOSION, VOID, FIRE -> true;
            default -> false;
        };
    }

    /** Блок, который ранит: под ногами или вплотную к телу; {@code null} — неизвестен. */
    private static Block culprit(Entity victim, DamageCause cause) {
        if (cause == DamageCause.VOID || cause == DamageCause.BLOCK_EXPLOSION) {
            return null;
        }
        Block feet = victim.getLocation().getBlock();
        if (cause == DamageCause.HOT_FLOOR) {
            return feet.getRelative(BlockFace.DOWN);
        }
        for (int y = 0; y <= 2; y++) {
            for (int[] d : new int[][] {{0, 0}, {1, 0}, {-1, 0}, {0, 1}, {0, -1}}) {
                Block b = feet.getRelative(d[0], y == 2 ? -1 : y, d[1]);
                String key = b.getType().getKey().getKey();
                boolean hurts = switch (cause) {
                    case LAVA -> key.equals("lava");
                    case CAMPFIRE -> key.endsWith("campfire");
                    case FIRE -> key.endsWith("fire");
                    default -> key.equals("cactus") || key.equals("sweet_berry_bush");
                };
                if (hurts) {
                    return b;
                }
            }
        }
        return feet;
    }

    /** {@code моб x y z опыт\nпредмет…} → {@code опыт\nпредмет…} или {@code c здоровье}. */
    private static String death(EventTable.Ctx c) {
        if (!(c.entity(0) instanceof LivingEntity mob)) {
            return "";
        }
        List<ItemStack> drops = new ArrayList<>();
        for (int i = 1; i < c.lines(); i++) {
            drops.add(StackImpl.parse(c.line(i)));
        }
        EntityDamageEvent last = last(mob.getUniqueId());
        UUID killer = c.f(5).equals("-") ? null : UUID.fromString(c.f(5));
        DYING.put(mob.getUniqueId(), java.util.Optional.ofNullable(killer));
        try {
            return death(c, mob, drops, last);
        } finally {
            DYING.remove(mob.getUniqueId());
        }
    }

    /** Убийца мобов, чья смерть прямо сейчас у плагинов. */
    private static final java.util.Map<UUID, java.util.Optional<UUID>> DYING =
            new java.util.concurrent.ConcurrentHashMap<>();

    static UUID killerOf(UUID mob) {
        var killer = DYING.get(mob);
        return killer == null ? null : killer.orElse(null);
    }

    private static String death(EventTable.Ctx c, LivingEntity mob, List<ItemStack> drops, EntityDamageEvent last) {
        var e = new EntityDeathEvent(mob, last != null ? last.getDamageSource() : Events.source("minecraft:generic"),
                drops, c.i(4));
        if (c.call(e)) {
            double back = e.getReviveHealth();
            return "c " + (float) (back > 0 ? back : mob.getMaxHealth());
        }
        remember(mob.getUniqueId(), null);
        StringBuilder out = new StringBuilder().append(e.getDroppedExp());
        for (ItemStack s : e.getDrops()) {
            String line = StackImpl.line(s);
            if (line != null) {
                out.append('\n').append(line);
            }
        }
        return out.toString();
    }

    /** {@code стрелок снаряд сила РУКА тратить\nоружие\nбоеприпас} → {@code c}, {@code 1}/{@code 0} или пусто. */
    private static String shootBow(EventTable.Ctx c) {
        if (!(c.entity(0) instanceof LivingEntity shooter)) {
            return "";
        }
        Entity shot = c.entity(1);
        if (shot == null) {
            return "c";
        }
        boolean consume = c.b(4);
        ItemStack ammo = c.stack(2);
        var e = new EntityShootBowEvent(shooter, c.stack(1), ammo, shot, c.of(EquipmentSlot.class, 3), c.fl(2), consume);
        if (c.call(e)) {
            return "c";
        }
        // `setProjectile`: вместо стрелы летит сущность плагина.
        if (!e.getProjectile().getUniqueId().equals(shot.getUniqueId())) {
            shot.remove();
        }
        return e.shouldConsumeItem() == consume ? "" : e.shouldConsumeItem() ? "1" : "0";
    }

    /** {@code снаряд x y z\nцель} ({@code B x y z}, сущность или {@code -}) → {@code c} или пусто. */
    private static String hit(EventTable.Ctx c) {
        if (!(c.entity(0) instanceof Projectile shot)) {
            return "";
        }
        String target = c.line(1);
        Entity entity = null;
        Block block = null;
        BlockFace face = null;
        if (target.startsWith("B ")) {
            String[] b = target.split(" ");
            block = c.world().getBlockAt(Integer.parseInt(b[1]), Integer.parseInt(b[2]), Integer.parseInt(b[3]));
            face = face(c.at(1), block);
        } else {
            entity = c.entity(target);
        }
        return c.cancel(new ProjectileHitEvent(shot, entity, block, face));
    }

    /** Грань, в которую вошёл снаряд: та, к которой точка удара ближе всего. */
    static BlockFace face(Location at, Block block) {
        BlockFace best = BlockFace.UP;
        double most = Double.NEGATIVE_INFINITY;
        for (BlockFace f : new BlockFace[] {BlockFace.UP, BlockFace.DOWN, BlockFace.NORTH,
                BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST}) {
            double d = (at.getX() - block.getX() - 0.5) * f.getModX()
                    + (at.getY() - block.getY() - 0.5) * f.getModY()
                    + (at.getZ() - block.getZ() - 0.5) * f.getModZ();
            if (d > most) {
                most = d;
                best = f;
            }
        }
        return best;
    }
}
