package dev.chunkwake.bridge;

import com.destroystokyo.paper.event.entity.EnderDragonFireballHitEvent;
import com.destroystokyo.paper.event.entity.EnderDragonShootFireballEvent;
import com.destroystokyo.paper.event.entity.EndermanAttackPlayerEvent;
import com.destroystokyo.paper.event.entity.EndermanEscapeEvent;
import com.destroystokyo.paper.event.entity.PlayerNaturallySpawnCreaturesEvent;
import io.papermc.paper.event.block.BellRevealRaiderEvent;
import io.papermc.paper.event.block.BlockLockCheckEvent;
import io.papermc.paper.event.entity.EntityDamageItemEvent;
import io.papermc.paper.event.entity.ShulkerDuplicateEvent;
import io.papermc.paper.event.entity.TameableDeathMessageEvent;
import io.papermc.paper.event.entity.WaterBottleSplashEvent;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.sound.Sound;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.Bat;
import org.bukkit.entity.DragonFireball;
import org.bukkit.entity.EnderDragon;
import org.bukkit.entity.Enderman;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Raider;
import org.bukkit.entity.Shulker;
import org.bukkit.entity.Tameable;
import org.bukkit.event.Event;
import org.bukkit.event.block.BellResonateEvent;
import org.bukkit.event.block.BlockShearEntityEvent;
import org.bukkit.event.entity.BatToggleSleepEvent;
import org.bukkit.event.inventory.HopperInventorySearchEvent;
import org.bukkit.inventory.Inventory;

/**
 * События таблицы {@link EventTable}: мелкие механики (номера 197, 225, 228 и
 * 396–419, {@code live::Event}; сторона Rust — {@code play/small_mechanics.rs},
 * {@code play/bells.rs} и соседние).
 */
@SuppressWarnings({"deprecation", "removal"})
final class SmallEventTable {
    private SmallEventTable() {}

    static void register() {
        registerMobs();
        registerDragon();
        registerBlocks();
    }

    private static <T> T as(Class<T> type, Entity e) {
        return type.isInstance(e) ? type.cast(e) : null;
    }

    private static void registerMobs() {
        EventTable.on(197, SmallEventTable::waterSplash, WaterBottleSplashEvent.getHandlerList());
        // `копия родитель` → `c`.
        EventTable.on(225, c -> {
            Shulker child = as(Shulker.class, c.entity(0));
            Shulker parent = as(Shulker.class, c.entity(1));
            return child == null || parent == null ? "" : c.cancel(new ShulkerDuplicateEvent(child, parent));
        }, ShulkerDuplicateEvent.getHandlerList());
        // `питомец`, строкой ниже JSON сообщения → `c` или новое сообщение.
        EventTable.on(228, c -> {
            Tameable pet = as(Tameable.class, c.entity(0));
            if (pet == null) {
                return "";
            }
            var event = new TameableDeathMessageEvent(pet, c.component(1));
            return c.call(event) ? "c" : EventTable.json(event.deathMessage());
        }, TameableDeathMessageEvent.getHandlerList());
        // `мышь проснулась(0|1)` → `c`.
        EventTable.on(396, c -> {
            Bat bat = as(Bat.class, c.entity(0));
            return bat == null ? "" : c.cancel(new BatToggleSleepEvent(bat, c.b(1)));
        }, BatToggleSleepEvent.getHandlerList());
        // `эндермен игрок` → `c`.
        EventTable.on(400, c -> {
            Enderman enderman = as(Enderman.class, c.entity(0));
            Player player = as(Player.class, c.entity(1));
            return enderman == null || player == null ? ""
                    : c.cancel(new EndermanAttackPlayerEvent(enderman, player));
        }, EndermanAttackPlayerEvent.getHandlerList());
        // `эндермен ПРИЧИНА` → `c`.
        EventTable.on(401, c -> {
            Enderman enderman = as(Enderman.class, c.entity(0));
            return enderman == null ? ""
                    : c.cancel(new EndermanEscapeEvent(enderman, c.of(EndermanEscapeEvent.Reason.class, 1)));
        }, EndermanEscapeEvent.getHandlerList());
        // `моб урон`, строкой ниже стопка → `c` или новый урон.
        EventTable.on(404, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new EntityDamageItemEvent(e, c.stackOrAir(1), c.i(1));
            if (c.call(event)) {
                return "c";
            }
            return event.getDamage() == c.i(1) ? "" : Integer.toString(event.getDamage());
        }, EntityDamageItemEvent.getHandlerList());
        // Радиус спавна вокруг игрока в чанках → `c` или новый радиус.
        EventTable.on(410, c -> {
            Player player = c.player();
            if (player == null) {
                return "";
            }
            var event = new PlayerNaturallySpawnCreaturesEvent(player, (byte) c.i(0));
            return c.call(event) ? "c" : Byte.toString(event.getSpawnRadius());
        }, PlayerNaturallySpawnCreaturesEvent.getHandlerList());
    }

    private static void registerDragon() {
        // `дракон шар` → `c`.
        EventTable.on(402, c -> {
            EnderDragon dragon = as(EnderDragon.class, c.entity(0));
            DragonFireball ball = as(DragonFireball.class, c.entity(1));
            return dragon == null || ball == null ? ""
                    : c.cancel(new EnderDragonShootFireballEvent(dragon, ball));
        }, EnderDragonShootFireballEvent.getHandlerList());
        // `шар облако`, строкой ниже цели → `c`.
        EventTable.on(403, c -> {
            DragonFireball ball = as(DragonFireball.class, c.entity(0));
            AreaEffectCloud cloud = as(AreaEffectCloud.class, c.entity(1));
            if (ball == null || cloud == null) {
                return "";
            }
            return c.cancel(new EnderDragonFireballHitEvent(ball, living(c, c.line(1)).keySet(), cloud));
        }, EnderDragonFireballHitEvent.getHandlerList());
    }

    private static void registerBlocks() {
        // `x y z`, строкой ниже рейдеры → `;` и оставшиеся.
        EventTable.on(398, c -> {
            var raiders = living(c, c.line(1));
            var event = new BellResonateEvent(c.block(0), new ArrayList<>(raiders.keySet()));
            c.call(event);
            return tokens(raiders, event.getResonatedEntities(), ";");
        }, BellResonateEvent.getHandlerList());
        // `x y z рейдер` → `c`.
        EventTable.on(399, c -> {
            Raider raider = as(Raider.class, c.entity(3));
            return raider == null ? "" : c.cancel(new BellRevealRaiderEvent(c.block(0), raider));
        }, BellRevealRaiderEvent.getHandlerList());
        EventTable.on(406, SmallEventTable::lockCheck, BlockLockCheckEvent.getHandlerList());
        // `x y z моб`, строкой ниже ножницы → `c`. Список добычи пуст: её
        // разыгрывает ядро после ответа.
        EventTable.on(407, c -> {
            Entity e = c.entity(3);
            return e == null ? ""
                    : c.cancel(new BlockShearEntityEvent(c.block(0), e, c.stackOrAir(1), new ArrayList<>()));
        }, BlockShearEntityEvent.getHandlerList());
        EventTable.on(408, SmallEventTable::hopperSearch, HopperInventorySearchEvent.getHandlerList());
    }

    /** Живые сущности списка {@code токен;…} по порядку и их токены. */
    private static Map<LivingEntity, String> living(EventTable.Ctx c, String list) {
        Map<LivingEntity, String> out = new LinkedHashMap<>();
        for (String token : list.split(";")) {
            if (c.entity(token) instanceof LivingEntity e) {
                out.put(e, token);
            }
        }
        return out;
    }

    private static String tokens(Map<LivingEntity, String> known, Iterable<LivingEntity> kept, String prefix) {
        List<String> out = new ArrayList<>();
        Map<LivingEntity, String> byIdentity = new IdentityHashMap<>(known);
        for (LivingEntity e : kept) {
            String token = byIdentity.get(e);
            if (token != null) {
                out.add(token);
            }
        }
        return prefix + String.join(";", out);
    }

    /**
     * {@code x y z попавший bx by bz грань}, стопка, урон, тушение, увлажнение →
     * {@code c} или три списка после плагинов.
     */
    private static String waterSplash(EventTable.Ctx c) {
        var damage = living(c, c.line(2));
        var extinguish = living(c, c.line(3));
        var rehydrate = living(c, c.line(4));
        Map<LivingEntity, Double> intensities = new LinkedHashMap<>();
        damage.keySet().forEach(e -> intensities.put(e, 1.0));
        // Плагин может добавить цель из другого списка: токены общие.
        Map<LivingEntity, String> all = new LinkedHashMap<>(damage);
        all.putAll(extinguish);
        all.putAll(rehydrate);
        boolean onBlock = !c.f(4).equals("-");
        Block block = onBlock ? c.block(4) : null;
        BlockFace face = onBlock ? c.face(7) : null;
        Set<LivingEntity> wet = new LinkedHashSet<>(rehydrate.keySet());
        Set<LivingEntity> burning = new LinkedHashSet<>(extinguish.keySet());
        var potion = EntityEventTable.Potion.of(c, c.at(0), c.stackOrAir(1));
        var event = new WaterBottleSplashEvent(potion, c.entity(3), block, face, intensities, wet, burning);
        if (c.call(event)) {
            return "c";
        }
        return tokens(all, event.getToDamage(), "") + "\n"
                + tokens(all, event.getToExtinguish(), "") + "\n"
                + tokens(all, event.getToRehydrate(), "");
    }

    /** {@code x y z} → пусто, {@code a}, {@code d\nсообщение\nзвук} или {@code k\nстопка}. */
    private static String lockCheck(EventTable.Ctx c) {
        Player player = c.player();
        if (player == null) {
            return "";
        }
        Block block = c.block(0);
        var message = Component.translatable("container.isLocked",
                Component.translatable(block.getType().translationKey()));
        var sound = Sound.sound(Key.key("block.chest.locked"), Sound.Source.BLOCK, 1.0f, 1.0f);
        var event = new BlockLockCheckEvent(block, player, message, sound);
        c.call(event);
        if (event.getResult() == Event.Result.ALLOW) {
            return "a";
        }
        if (event.getResult() == Event.Result.DENY) {
            Component text = event.getLockedMessage();
            Sound noise = event.getLockedSound();
            return "d\n" + (text == null ? "-" : GsonComponentSerializer.gson().serialize(text)) + "\n"
                    + (noise == null ? "-" : noise.name().asString());
        }
        return event.isUsingCustomKeyItemStack() ? "k\n" + EventTable.line(event.getKeyItem()) : "";
    }

    /** {@code воронка(x y z) x y z SOURCE|DESTINATION имя|-} → пусто, {@code -} или {@code x y z}. */
    private static String hopperSearch(EventTable.Ctx c) {
        boolean found = !c.f(7).equals("-");
        String[] at = {c.f(3), c.f(4), c.f(5), c.f(7)};
        Inventory inventory = found ? BlockEvents.inventory(c.world(), at, 0) : null;
        var event = new HopperInventorySearchEvent(inventory,
                c.of(HopperInventorySearchEvent.ContainerType.class, 6), c.block(0), c.block(3));
        c.call(event);
        Inventory now = event.getInventory();
        if (now == inventory) {
            return "";
        }
        var where = now == null ? null : now.getLocation();
        return where == null ? "-" : where.getBlockX() + " " + where.getBlockY() + " " + where.getBlockZ();
    }
}
