package dev.chunkwake.bridge;

import com.destroystokyo.paper.block.TargetBlockInfo;
import com.destroystokyo.paper.entity.TargetEntityInfo;
import java.util.Collection;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ThreadLocalRandom;
import org.bukkit.Bukkit;
import org.bukkit.GameMode;
import org.bukkit.Material;
import org.bukkit.Sound;
import org.bukkit.attribute.Attribute;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.entity.Item;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.event.entity.EntityRegainHealthEvent;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.Damageable;
import org.bukkit.util.Vector;

/** Методы {@code LivingEntity}, одинаковые у игроков и мобов. */
interface LivingExtras {
    /** {@code getCollidableExemptions}: набор меняет плагин, живёт до выхода сущности. */
    Map<UUID, Set<UUID>> EXEMPT = new ConcurrentHashMap<>();

    LivingEntity living();

    private String body(String op) { return Bridge.world("body " + living().getEntityId() + " " + op).trim(); }

    // --- стрелы и жала в теле ---

    default int getArrowsInBody() { return EntityExtras.number(body("arrows")); }

    default void setArrowsInBody(int count, boolean fireEvent) {
        if (count < 0) {
            throw new IllegalArgumentException("New arrow amount must be non-negative");
        }
        body((fireEvent ? "arrows " : "arrows! ") + count);
    }

    default int getArrowCooldown() { return EntityExtras.number(body("arrowtime")); }

    default void setArrowCooldown(int ticks) {
        if (ticks < 0) {
            throw new IllegalArgumentException("New amount of ticks before next arrow removal must be non-negative");
        }
        body("arrowtime " + ticks);
    }

    default int getBeeStingersInBody() { return EntityExtras.number(body("stings")); }

    default void setBeeStingersInBody(int count) {
        if (count < 0) {
            throw new IllegalArgumentException("New bee stinger amount must be non-negative");
        }
        body("stings " + count);
    }

    default int getBeeStingerCooldown() { return EntityExtras.number(body("stingtime")); }

    default void setBeeStingerCooldown(int ticks) {
        if (ticks < 0) {
            throw new IllegalArgumentException(
                    "New amount of ticks before next bee stinger removal must be non-negative");
        }
        body("stingtime " + ticks);
    }

    // --- память и значок на полосе локатора ---

    /** {@code getMemory}: у жителя свои ключи берутся из мозга, остальные помнит мост. */
    @SuppressWarnings("unchecked")
    default <T> T getMemory(org.bukkit.entity.memory.MemoryKey<T> key) {
        if (key == null) {
            throw new IllegalArgumentException("memoryKey cannot be null");
        }
        return (T) PluginState.memory(living().getUniqueId(), key);
    }

    default <T> void setMemory(org.bukkit.entity.memory.MemoryKey<T> key, T value) {
        if (key == null) {
            throw new IllegalArgumentException("memoryKey cannot be null");
        }
        PluginState.memory(living().getUniqueId(), key, value);
    }

    private String[] waypoint(String op) {
        return Bridge.world("ent " + living().getUniqueId() + " waypoint" + op).split("\n", 2);
    }

    default org.bukkit.Color getWaypointColor() {
        String color = waypoint("")[0].trim();
        return color.isEmpty() || color.equals("-") ? null
                : org.bukkit.Color.fromRGB(Integer.parseInt(color) & 0xFFFFFF);
    }

    default void setWaypointColor(org.bukkit.Color color) {
        waypoint(" color " + (color == null ? "-" : Integer.toString(color.asRGB())));
    }

    default net.kyori.adventure.key.Key getWaypointStyle() {
        String[] icon = waypoint("");
        return net.kyori.adventure.key.Key.key(icon.length > 1 ? icon[1].trim() : "minecraft:default");
    }

    default void setWaypointStyle(net.kyori.adventure.key.Key style) {
        waypoint(" style " + (style == null ? "-" : style.asString()));
    }

    // --- столкновения ---

    default boolean isCollidable() { return !body("collides").equals("0"); }

    default void setCollidable(boolean collidable) { body("collides " + (collidable ? 1 : 0)); }

    default Set<UUID> getCollidableExemptions() {
        return EXEMPT.computeIfAbsent(living().getUniqueId(), k -> ConcurrentHashMap.newKeySet());
    }

    /** {@code LivingEntity.knockback} с учётом сопротивления отбрасыванию. */
    default void knockback(double strength, double dirX, double dirZ) {
        if (strength <= 0) {
            throw new IllegalArgumentException("Knockback strength must be > 0");
        }
        LivingEntity self = living();
        var resistance = self.getAttribute(Attribute.KNOCKBACK_RESISTANCE);
        double power = strength * (1.0 - (resistance == null ? 0 : resistance.getValue()));
        double len = Math.hypot(dirX, dirZ);
        if (power <= 0 || len < 1e-5) {
            return;
        }
        Vector v = self.getVelocity();
        self.setVelocity(new Vector(v.getX() / 2 - dirX / len * power,
                self.isOnGround() ? Math.min(0.4, v.getY() / 2 + power) : v.getY(),
                v.getZ() / 2 - dirZ / len * power));
    }

    // --- взгляд: старые формы ---

    default Block getTargetBlock(int max, TargetBlockInfo.FluidMode fluid) {
        return living().getTargetBlockExact(max, fluid.bukkit);
    }

    default BlockFace getTargetBlockFace(int max, TargetBlockInfo.FluidMode fluid) {
        return living().getTargetBlockFace(max, fluid.bukkit);
    }

    default TargetBlockInfo getTargetBlockInfo(int max, TargetBlockInfo.FluidMode fluid) {
        var hit = living().rayTraceBlocks(max, fluid.bukkit);
        return hit == null || hit.getHitBlock() == null ? null
                : new TargetBlockInfo(hit.getHitBlock(), hit.getHitBlockFace());
    }

    default TargetEntityInfo getTargetEntityInfo(int max, boolean ignoreBlocks) {
        var hit = living().rayTraceEntities(max, ignoreBlocks);
        return hit == null || hit.getHitEntity() == null ? null
                : new TargetEntityInfo(hit.getHitEntity(), hit.getHitPosition());
    }

    // --- звуки ---

    default Sound getFallDamageSoundSmall() {
        return living() instanceof Player ? Sound.ENTITY_PLAYER_SMALL_FALL
                : living() instanceof org.bukkit.entity.Enemy ? Sound.ENTITY_HOSTILE_SMALL_FALL
                : Sound.ENTITY_GENERIC_SMALL_FALL;
    }

    default Sound getFallDamageSoundBig() {
        return living() instanceof Player ? Sound.ENTITY_PLAYER_BIG_FALL
                : living() instanceof org.bukkit.entity.Enemy ? Sound.ENTITY_HOSTILE_BIG_FALL
                : Sound.ENTITY_GENERIC_BIG_FALL;
    }

    default Sound getFallDamageSound(int height) {
        return height > 4 ? getFallDamageSoundBig() : getFallDamageSoundSmall();
    }

    default Sound getDrinkingSound(ItemStack item) {
        return item != null && item.getType() == Material.HONEY_BOTTLE ? Sound.ITEM_HONEY_BOTTLE_DRINK
                : Sound.ENTITY_GENERIC_DRINK;
    }

    default Sound getEatingSound(ItemStack item) { return Sound.ENTITY_GENERIC_EAT; }

    // --- износ и поломка ---

    /** Коды {@code LivingEntity.entityEventForEquipmentBreak}. */
    private static int breakCode(EquipmentSlot slot) {
        return switch (slot) {
            case HAND -> 47;
            case OFF_HAND -> 48;
            case HEAD -> 49;
            case CHEST -> 50;
            case LEGS -> 51;
            case FEET -> 52;
            case BODY -> 65;
            case SADDLE -> 68;
        };
    }

    default void broadcastSlotBreak(EquipmentSlot slot) {
        Bridge.world("ent " + living().getUniqueId() + " status " + breakCode(slot));
    }

    default void broadcastSlotBreak(EquipmentSlot slot, Collection<Player> players) {
        for (Player p : players) {
            Bridge.world("ent " + p.getUniqueId() + " showstatus " + living().getEntityId() + " " + breakCode(slot));
        }
    }

    /** {@code ItemStack.hurtAndBreak}: Прочность, событие игрока, поломка. */
    private ItemStack wear(ItemStack stack, int amount, EquipmentSlot slot) {
        if (stack == null || stack.isEmpty() || amount <= 0
                || !(stack.getItemMeta() instanceof Damageable meta) || meta.isUnbreakable()) {
            return stack;
        }
        int max = meta.hasMaxDamage() ? meta.getMaxDamage() : stack.getType().getMaxDurability();
        LivingEntity self = living();
        if (max <= 0 || self instanceof Player p && p.getGameMode() == GameMode.CREATIVE) {
            return stack;
        }
        int level = stack.getEnchantmentLevel(Enchantment.UNBREAKING);
        boolean armor = Tag.ARMOR.contains(stack.getType());
        int wear = 0;
        for (int i = 0; i < amount; i++) {
            var random = ThreadLocalRandom.current();
            // `unbreaking.json`: у брони 60 % ударов проходят всегда.
            boolean spared = level > 0 && !(armor && random.nextFloat() < 0.6F)
                    && random.nextInt(level + 1) > 0;
            wear += spared ? 0 : 1;
        }
        if (self instanceof Player p) {
            var event = new org.bukkit.event.player.PlayerItemDamageEvent(p, stack, wear, amount);
            Bukkit.getPluginManager().callEvent(event);
            if (event.isCancelled()) {
                return stack;
            }
            wear = event.getDamage();
        }
        if (wear <= 0) {
            return stack;
        }
        if (meta.getDamage() + wear < max) {
            meta.setDamage(meta.getDamage() + wear);
            stack.setItemMeta(meta);
            return stack;
        }
        if (self instanceof Player p) {
            Bukkit.getPluginManager().callEvent(new org.bukkit.event.player.PlayerItemBreakEvent(p, stack));
        }
        if (slot != null) {
            broadcastSlotBreak(slot);
        }
        stack.setAmount(stack.getAmount() - 1);
        return stack;
    }

    default ItemStack damageItemStack(ItemStack stack, int amount) { return wear(stack, amount, null); }

    default void damageItemStack(EquipmentSlot slot, int amount) {
        var worn = living().getEquipment();
        if (worn == null) {
            return;
        }
        ItemStack stack = worn.getItem(slot);
        if (stack != null && !stack.isEmpty()) {
            worn.setItem(slot, wear(stack.clone(), amount, slot), true);
        }
    }

    /** Материалы доспехов: у них своя доля Прочности. */
    final class Tag {
        static final Set<Material> ARMOR = armor();

        private Tag() {}

        private static Set<Material> armor() {
            Set<Material> out = java.util.EnumSet.noneOf(Material.class);
            for (Material m : Material.values()) {
                String n = m.name();
                if (!m.isLegacy() && (n.endsWith("_HELMET") || n.endsWith("_CHESTPLATE")
                        || n.endsWith("_LEGGINGS") || n.endsWith("_BOOTS"))) {
                    out.add(m);
                }
            }
            return out;
        }
    }

    // --- прочее ---

    /** {@code LivingEntity.canUseSlot}: у тела и седла свои владельцы. */
    default boolean canUseEquipmentSlot(EquipmentSlot slot) {
        return slot != EquipmentSlot.BODY && slot != EquipmentSlot.SADDLE
                || living() instanceof org.bukkit.entity.AbstractHorse
                || living() instanceof org.bukkit.entity.Wolf && slot == EquipmentSlot.BODY;
    }

    default boolean isRiptiding() { return living().getPose() == org.bukkit.entity.Pose.SPIN_ATTACK; }

    default boolean canBreatheUnderwater() {
        return org.bukkit.Tag.ENTITY_TYPES_CAN_BREATHE_UNDER_WATER.isTagged(living().getType());
    }

    default void playPickupItemAnimation(Item item, int quantity) {
        Bridge.world("ent " + living().getUniqueId() + " take " + item.getEntityId() + " " + quantity);
    }

    default void heal(double amount, EntityRegainHealthEvent.RegainReason reason) {
        if (amount < 0) {
            throw new IllegalArgumentException("Amount must be non-negative");
        }
        LivingEntity self = living();
        var event = new EntityRegainHealthEvent(self, amount, reason);
        Bukkit.getPluginManager().callEvent(event);
        if (!event.isCancelled() && !self.isDead()) {
            var max = self.getAttribute(Attribute.MAX_HEALTH);
            double limit = max == null ? 20 : max.getValue();
            self.setHealth(Math.min(limit, self.getHealth() + event.getAmount()));
        }
    }

    /** {@code CraftLivingEntity.kill}: смерть от источника, даже у неуязвимых. */
    default void kill(org.bukkit.damage.DamageSource source) {
        LivingEntity self = living();
        if (self.isDead()) {
            return;
        }
        self.damage(Float.MAX_VALUE, source);
        if (!self.isDead()) {
            self.setHealth(0);
        }
    }
}
