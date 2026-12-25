package dev.chunkwake.bridge;

import com.destroystokyo.paper.event.entity.EnderDragonFlameEvent;
import com.destroystokyo.paper.event.entity.EntityJumpEvent;
import com.destroystokyo.paper.event.entity.EntityPathfindEvent;
import com.destroystokyo.paper.event.entity.EntityTeleportEndGatewayEvent;
import com.destroystokyo.paper.event.entity.EntityZapEvent;
import com.destroystokyo.paper.event.entity.SlimeChangeDirectionEvent;
import com.destroystokyo.paper.event.entity.SlimeSwimEvent;
import com.destroystokyo.paper.event.entity.SlimeTargetLivingEntityEvent;
import com.destroystokyo.paper.event.entity.SlimeWanderEvent;
import com.destroystokyo.paper.event.entity.TurtleGoHomeEvent;
import com.destroystokyo.paper.event.entity.TurtleLayEggEvent;
import com.destroystokyo.paper.event.entity.TurtleStartDiggingEvent;
import com.destroystokyo.paper.event.entity.WitchConsumePotionEvent;
import com.destroystokyo.paper.event.entity.WitchReadyPotionEvent;
import io.papermc.paper.event.block.DragonEggFormEvent;
import io.papermc.paper.event.entity.EntityAttemptSmashAttackEvent;
import io.papermc.paper.event.entity.EntityAttemptSpinAttackEvent;
import io.papermc.paper.event.entity.EntityConstructEvent;
import io.papermc.paper.event.entity.EntityDyeEvent;
import io.papermc.paper.event.entity.EntityEffectTickEvent;
import io.papermc.paper.event.entity.EntityFertilizeEggEvent;
import io.papermc.paper.event.entity.EntityIgniteEvent;
import io.papermc.paper.event.entity.EntityLoadCrossbowEvent;
import io.papermc.paper.event.entity.EntityLungeEvent;
import io.papermc.paper.event.entity.EntityToggleSitEvent;
import io.papermc.paper.event.entity.ItemTransportingEntityValidateTargetEvent;
import io.papermc.paper.event.entity.SulfurCubeSwallowItemEvent;
import io.papermc.paper.event.player.PlayerToggleEntityAgeLockEvent;
import org.bukkit.DyeColor;
import org.bukkit.entity.AbstractCubeMob;
import org.bukkit.entity.AreaEffectCloud;
import org.bukkit.entity.EnderDragon;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LightningStrike;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.SulfurCube;
import org.bukkit.entity.Turtle;
import org.bukkit.entity.Witch;
import org.bukkit.event.entity.EntityEnterBlockEvent;
import org.bukkit.event.entity.PigZapEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.potion.PotionEffectType;

/**
 * События таблицы {@link EventTable}: поведение мобов и связанные с ним блоки
 * (номера 360–399, {@code live::Event}; сторона Rust —
 * {@code play/mob_events.rs}).
 */
@SuppressWarnings({"deprecation", "removal"})
final class MobEventTable {
    private MobEventTable() {}

    static void register() {
        registerAnimals();
        registerAi();
        registerItems();
        registerBlocks();
    }

    private static <T> T as(Class<T> type, Entity e) {
        return type.isInstance(e) ? type.cast(e) : null;
    }

    /** Приручённые, черепахи, краски, яйца. */
    private static void registerAnimals() {
        // `моб ЦВЕТ uuid` → `c`, пусто или другой цвет.
        EventTable.on(360, c -> {
            Entity e = c.entity(0);
            Player p = c.player(c.f(2));
            if (e == null || p == null) {
                return "";
            }
            var event = new EntityDyeEvent(e, c.of(DyeColor.class, 1), p);
            return c.call(event) ? "c" : event.getColor().name();
        }, EntityDyeEvent.getHandlerList());
        // `моб сидит(0|1)` → `c`.
        EventTable.on(361, c -> {
            Entity e = c.entity(0);
            return e == null ? "" : c.cancel(new EntityToggleSitEvent(e, c.b(1)));
        }, EntityToggleSitEvent.getHandlerList());
        // `моб uuid РУКА будет(0|1)` и стопка → `c`.
        EventTable.on(362, c -> {
            LivingEntity e = as(LivingEntity.class, c.entity(0));
            Player p = c.player(c.f(1));
            if (e == null || p == null) {
                return "";
            }
            return c.cancel(new PlayerToggleEntityAgeLockEvent(p, e, c.stackOrAir(1),
                    c.of(EquipmentSlot.class, 2), c.b(3)));
        }, PlayerToggleEntityAgeLockEvent.getHandlerList());
        // `мать отец uuid|- опыт` и стопка → `c` или опыт.
        EventTable.on(363, c -> {
            LivingEntity mother = as(LivingEntity.class, c.entity(0));
            LivingEntity father = as(LivingEntity.class, c.entity(1));
            if (mother == null || father == null) {
                return "";
            }
            var event = new EntityFertilizeEggEvent(mother, father, c.player(c.f(2)), c.stack(1), c.i(3));
            return c.call(event) ? "c" : String.valueOf(event.getExperience());
        }, EntityFertilizeEggEvent.getHandlerList());
        EventTable.on(364, c -> {
            Turtle t = as(Turtle.class, c.entity(0));
            return t == null ? "" : c.cancel(new TurtleGoHomeEvent(t));
        }, TurtleGoHomeEvent.getHandlerList());
        // `черепаха x y z` → `c`.
        EventTable.on(365, c -> {
            Turtle t = as(Turtle.class, c.entity(0));
            return t == null ? "" : c.cancel(new TurtleStartDiggingEvent(t, c.at(1)));
        }, TurtleStartDiggingEvent.getHandlerList());
        // `черепаха x y z яиц` → `c` или число яиц.
        EventTable.on(366, c -> {
            Turtle t = as(Turtle.class, c.entity(0));
            if (t == null) {
                return "";
            }
            var event = new TurtleLayEggEvent(t, c.at(1), c.i(4));
            return c.call(event) ? "c" : String.valueOf(event.getEggCount());
        }, TurtleLayEggEvent.getHandlerList());
    }

    /** Прыжки, пути, слизни, ведьмы, молния, дракон. */
    private static void registerAi() {
        EventTable.on(367, c -> {
            LivingEntity e = as(LivingEntity.class, c.entity(0));
            return e == null ? "" : c.cancel(new EntityJumpEvent(e));
        }, EntityJumpEvent.getHandlerList());
        // `моб x y z цель|-` → `c`.
        EventTable.on(368, c -> {
            Entity e = c.entity(0);
            return e == null ? "" : c.cancel(new EntityPathfindEvent(e, c.at(1), c.entity(4)));
        }, EntityPathfindEvent.getHandlerList());
        EventTable.on(369, c -> {
            AbstractCubeMob m = as(AbstractCubeMob.class, c.entity(0));
            return m == null ? "" : c.cancel(new SlimeWanderEvent(m));
        }, SlimeWanderEvent.getHandlerList());
        // `SlimeSwimEvent` — наследник блуждания и делит с ним список слушателей.
        EventTable.on(370, c -> {
            AbstractCubeMob m = as(AbstractCubeMob.class, c.entity(0));
            return m == null ? "" : c.cancel(new SlimeSwimEvent(m));
        }, SlimeSwimEvent.getHandlerList());
        EventTable.on(371, c -> {
            AbstractCubeMob m = as(AbstractCubeMob.class, c.entity(0));
            LivingEntity target = as(LivingEntity.class, c.entity(1));
            return m == null || target == null ? "" : c.cancel(new SlimeTargetLivingEntityEvent(m, target));
        }, SlimeTargetLivingEntityEvent.getHandlerList());
        // `слизень угол` → `c` или новый угол.
        EventTable.on(372, c -> {
            AbstractCubeMob m = as(AbstractCubeMob.class, c.entity(0));
            if (m == null) {
                return "";
            }
            var event = new SlimeChangeDirectionEvent(m, c.fl(1));
            return c.call(event) ? "c" : String.valueOf(event.getNewYaw());
        }, SlimeChangeDirectionEvent.getHandlerList());
        // `ведьма` и зелье → `c`, пусто или другое зелье.
        EventTable.on(373, c -> {
            Witch w = as(Witch.class, c.entity(0));
            ItemStack potion = c.stack(1);
            if (w == null || potion == null) {
                return "";
            }
            var event = new WitchReadyPotionEvent(w, potion.clone());
            if (c.call(event) || event.getPotion() == null || event.getPotion().isEmpty()) {
                return "c";
            }
            return event.getPotion().equals(potion) ? "" : EventTable.line(event.getPotion());
        }, WitchReadyPotionEvent.getHandlerList());
        EventTable.on(374, c -> {
            Witch w = as(Witch.class, c.entity(0));
            ItemStack potion = c.stack(1);
            return w == null || potion == null ? "" : c.cancel(new WitchConsumePotionEvent(w, potion));
        }, WitchConsumePotionEvent.getHandlerList());
        // `кто чем_стал молния` → `c`; свинье — `PigZapEvent`.
        EventTable.on(380, c -> {
            Entity from = c.entity(0);
            Entity to = c.entity(1);
            if (from == null || to == null) {
                return "";
            }
            LightningStrike bolt = (LightningStrike) new LightningStrikeImpl(
                    c.world, from.getLocation(), false).api;
            var pig = as(org.bukkit.entity.Pig.class, from);
            var piglin = as(org.bukkit.entity.PigZombie.class, to);
            return c.cancel(pig != null && piglin != null
                    ? new PigZapEvent(pig, bolt, piglin) : new EntityZapEvent(from, bolt, to));
        }, EntityZapEvent.getHandlerList(), PigZapEvent.getHandlerList());
        // `дракон облако` → `c`.
        EventTable.on(381, c -> {
            EnderDragon d = as(EnderDragon.class, c.entity(0));
            AreaEffectCloud cloud = as(AreaEffectCloud.class, c.entity(1));
            return d == null || cloud == null ? "" : c.cancel(new EnderDragonFlameEvent(d, cloud));
        }, EnderDragonFlameEvent.getHandlerList());
        // `кто тики` → `c` или тики.
        EventTable.on(383, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new EntityIgniteEvent(e, c.i(1));
            return c.call(event) ? "c" : String.valueOf(event.getFuseTime());
        }, EntityIgniteEvent.getHandlerList());
        // `кто эффект усиление` → `c`.
        EventTable.on(384, c -> {
            LivingEntity e = as(LivingEntity.class, c.entity(0));
            var key = org.bukkit.NamespacedKey.fromString(c.f(1));
            PotionEffectType type = key == null ? null : org.bukkit.Registry.EFFECT.get(key);
            return e == null || type == null ? "" : c.cancel(new EntityEffectTickEvent(e, type, c.i(2)));
        }, EntityEffectTickEvent.getHandlerList());
        // `кто x y z` (пчела входит в улей) → `c`.
        EventTable.on(386, c -> {
            Entity e = c.entity(0);
            return e == null ? "" : c.cancel(new EntityEnterBlockEvent(e, c.block(1)));
        }, EntityEnterBlockEvent.getHandlerList());
        // `кто x y z fx fy fz tx ty tz` → `c` или новая точка выхода.
        EventTable.on(387, c -> {
            Entity e = c.entity(0);
            if (e == null || !(c.block(1).getState() instanceof org.bukkit.block.EndGateway gateway)) {
                return "";
            }
            var event = new EntityTeleportEndGatewayEvent(e, c.at(4), c.at(7), gateway);
            if (c.call(event) || event.getTo() == null) {
                return "c";
            }
            var to = event.getTo();
            return to.getX() + " " + to.getY() + " " + to.getZ();
        }, EntityTeleportEndGatewayEvent.getHandlerList());
        // `голем x y z` → `c` (контейнер не годится).
        EventTable.on(388, c -> {
            Entity e = c.entity(0);
            if (e == null) {
                return "";
            }
            var event = new ItemTransportingEntityValidateTargetEvent(e, c.block(1));
            c.call(event);
            return event.isAllowed() ? "" : "c";
        }, ItemTransportingEntityValidateTargetEvent.getHandlerList());
    }

    /** Оружие, предметы и зелья. */
    private static void registerItems() {
        // `кто цель удар(0|1)` и оружие → `1` (удар сверху) или `0`.
        EventTable.on(390, c -> {
            LivingEntity e = as(LivingEntity.class, c.entity(0));
            LivingEntity target = as(LivingEntity.class, c.entity(1));
            if (e == null || target == null) {
                return "";
            }
            var event = new EntityAttemptSmashAttackEvent(e, target, c.stackOrAir(1), c.b(2));
            c.server.api.getPluginManager().callEvent(event);
            return switch (event.getResult()) {
                case ALLOW -> "1";
                case DENY -> "0";
                default -> c.f(2);
            };
        }, EntityAttemptSmashAttackEvent.getHandlerList());
        // `кто цель` → `c`.
        EventTable.on(391, c -> {
            LivingEntity e = as(LivingEntity.class, c.entity(0));
            LivingEntity target = as(LivingEntity.class, c.entity(1));
            return e == null || target == null ? "" : c.cancel(new EntityAttemptSpinAttackEvent(e, target));
        }, EntityAttemptSpinAttackEvent.getHandlerList());
        // `кто сила` → `c` или новая сила.
        EventTable.on(392, c -> {
            LivingEntity e = as(LivingEntity.class, c.entity(0));
            if (e == null) {
                return "";
            }
            var event = new EntityLungeEvent(e, c.i(1));
            return c.call(event) ? "c" : String.valueOf(event.getLungePower());
        }, EntityLungeEvent.getHandlerList());
        // `кто РУКА` и арбалет → `c`, `k` (снаряд не тратить) или пусто.
        EventTable.on(393, c -> {
            LivingEntity e = as(LivingEntity.class, c.entity(0));
            if (e == null) {
                return "";
            }
            var event = new EntityLoadCrossbowEvent(e, c.stackOrAir(1), c.of(EquipmentSlot.class, 1));
            if (c.call(event)) {
                return "c";
            }
            return event.shouldConsumeItem() ? "" : "k";
        }, EntityLoadCrossbowEvent.getHandlerList());
        // `куб uuid`, предмет и прежний → `c`.
        EventTable.on(395, c -> {
            SulfurCube cube = as(SulfurCube.class, c.entity(0));
            Player p = c.player(c.f(1));
            if (cube == null || p == null) {
                return "";
            }
            return c.cancel(new SulfurCubeSwallowItemEvent(cube, p, c.stackOrAir(1), c.stackOrAir(2)));
        }, SulfurCubeSwallowItemEvent.getHandlerList());
    }


    /** Постройки и яйцо дракона. */
    private static void registerBlocks() {
        // `сущность x,y,z;…` → `c`.
        EventTable.on(375, c -> {
            Entity e = c.entity(0);
            return e == null ? "" : c.cancel(new EntityConstructEvent(e, c.blocks(c.f(1))));
        }, EntityConstructEvent.getHandlerList());
        // `x y z` → `c`.
        EventTable.on(376, c -> {
            var block = c.block(0);
            var state = block.getState();
            state.setType(org.bukkit.Material.DRAGON_EGG);
            var battle = c.world().getEnderDragonBattle();
            return c.cancel(new DragonEggFormEvent(block, state, battle));
        }, DragonEggFormEvent.getHandlerList(), org.bukkit.event.block.BlockFormEvent.getHandlerList());
    }
}
