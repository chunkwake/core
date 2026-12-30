package dev.chunkwake.bridge;

import io.papermc.paper.math.Rotations;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.UUID;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Rotation;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.*;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;
import org.bukkit.util.EulerAngle;
import org.bukkit.util.Vector;

/** Методы немобовых сущностей поверх {@link EntityNbt}. */
final class ObjectFacets {
    private ObjectFacets() {}

    static void add(Class<?> cls, Facet.Ctx c, List<Object> out) {
        if (ArmorStand.class.isAssignableFrom(cls)) out.add(new StandFacet(c));
        if (ItemFrame.class.isAssignableFrom(cls)) out.add(new FrameFacet(c));
        if (Painting.class.isAssignableFrom(cls)) out.add(new PaintingFacet(c));
        if (Item.class.isAssignableFrom(cls)) out.add(new ItemFacet(c));
        if (Trident.class.isAssignableFrom(cls)) out.add(new TridentFacet(c));
        if (AbstractArrow.class.isAssignableFrom(cls)) out.add(new ArrowFacet(c));
        if (TNTPrimed.class.isAssignableFrom(cls)) out.add(new TntFacet(c));
        if (AreaEffectCloud.class.isAssignableFrom(cls)) out.add(new CloudFacet(c));
        if (FallingBlock.class.isAssignableFrom(cls)) out.add(new FallingFacet(c));
        if (EnderSignal.class.isAssignableFrom(cls)) out.add(new SignalFacet(c));
        if (FishHook.class.isAssignableFrom(cls)) out.add(new HookFacet(c));
        if (Minecart.class.isAssignableFrom(cls)) out.add(new CartFacet(c));
        if (org.bukkit.entity.minecart.SpawnerMinecart.class.isAssignableFrom(cls)) {
            out.add(new LootAndSpawnerFacets.SpawnerCartFacet(c));
        }
        if (com.destroystokyo.paper.loottable.LootableEntityInventory.class.isAssignableFrom(cls)) {
            out.add(new LootAndSpawnerFacets.LootFacet(c));
        }
        if (org.bukkit.entity.minecart.CommandMinecart.class.isAssignableFrom(cls)) out.add(new CommandCartFacet(c));
        if (org.bukkit.entity.minecart.ExplosiveMinecart.class.isAssignableFrom(cls)) out.add(new TntCartFacet(c));
        // Предметы не входят в `entity get`: жив, пока есть снимок.
        if (Item.class.isAssignableFrom(cls)) out.add(new PresenceFacet(c));
    }

    /** Стек из строки {@code stack_nbt}; пустая — {@code null}. */
    private static ItemStack item(Object line) {
        return line instanceof String text && !text.isEmpty() ? ItemBridge.parse(text) : null;
    }

    private static String item(ItemStack stack) {
        return stack == null || stack.getType().isAir() ? "" : ItemBridge.line(stack);
    }

    static final class PresenceFacet extends Facet {
        PresenceFacet(Ctx c) { super(c); }
        public boolean isValid() { return nbt.present(); }
        public boolean isDead() { return !nbt.present(); }
        public Location getLocation() {
            List<?> p = nbt.list("Pos");
            return p.size() == 3
                    ? new Location(c.world().api, ((Number) p.get(0)).doubleValue(),
                            ((Number) p.get(1)).doubleValue(), ((Number) p.get(2)).doubleValue())
                    : new Location(c.world().api, 0, 0, 0);
        }
    }

    /** Стойка: углы поз хранятся в градусах, замки — битами слота (и +8, +16). */
    static final class StandFacet extends Facet {
        StandFacet(Ctx c) { super(c); }

        // --- Damageable: здоровье стойки всегда полное, обычный урон её не берёт ---

        public double getHealth() { return 20; }
        @SuppressWarnings("deprecation")
        public double getMaxHealth() { return 20; }
        public double getAbsorptionAmount() { return 0; }
        /** {@code ArmorStand.hurtServer}: урон без особого источника не действует. */
        public void damage(double amount) { }
        public void heal(double amount, org.bukkit.event.entity.EntityRegainHealthEvent.RegainReason reason) { }
        public void kill(org.bukkit.damage.DamageSource source) { c.api.get().remove(); }
        public void setHealth(double health) {
            if (!(health >= 0) || health > 20) {
                throw new IllegalArgumentException("Health value (" + health + ") must be between 0 and 20");
            }
            if (health == 0) {
                c.api.get().remove();
            }
        }

        // --- снаряжение ({@code CraftEntityEquipment}) ---

        public org.bukkit.inventory.EntityEquipment getEquipment() {
            return Stub.of(org.bukkit.inventory.EntityEquipment.class, new StandGear(this));
        }
        ItemStack gear(EquipmentSlot slot) {
            String line = request("mob equip " + c.id + " " + name(slot));
            return line.isEmpty() ? ItemStack.empty() : ItemBridge.parse(line);
        }
        void gear(EquipmentSlot slot, ItemStack item) {
            request("mob setequip " + c.id + " " + name(slot)
                    + (item == null || item.isEmpty() ? "" : " " + ItemBridge.line(item)));
        }
        private static String name(EquipmentSlot slot) {
            return switch (SpeciesFacets.need(slot)) {
                case HAND -> "mainhand";
                case OFF_HAND -> "offhand";
                default -> slot.name().toLowerCase(java.util.Locale.ROOT);
            };
        }
        public ItemStack getItem(EquipmentSlot slot) { return gear(slot); }
        public void setItem(EquipmentSlot slot, ItemStack item) { gear(slot, item); }
        public ItemStack getItemInHand() { return gear(EquipmentSlot.HAND); }
        public void setItemInHand(ItemStack item) { gear(EquipmentSlot.HAND, item); }
        public ItemStack getHelmet() { return gear(EquipmentSlot.HEAD); }
        public void setHelmet(ItemStack item) { gear(EquipmentSlot.HEAD, item); }
        public ItemStack getChestplate() { return gear(EquipmentSlot.CHEST); }
        public void setChestplate(ItemStack item) { gear(EquipmentSlot.CHEST, item); }
        public ItemStack getLeggings() { return gear(EquipmentSlot.LEGS); }
        public void setLeggings(ItemStack item) { gear(EquipmentSlot.LEGS, item); }
        public ItemStack getBoots() { return gear(EquipmentSlot.FEET); }
        public void setBoots(ItemStack item) { gear(EquipmentSlot.FEET, item); }

        private Rotations rot(int i) {
            List<?> l = nbt.list("cw.pose" + i);
            return l.size() == 3
                    ? Rotations.ofDegrees(((Number) l.get(0)).doubleValue(), ((Number) l.get(1)).doubleValue(),
                            ((Number) l.get(2)).doubleValue())
                    : Rotations.ZERO;
        }
        private void rot(int i, double x, double y, double z) {
            nbt.write("cw.pose" + i, List.of((float) x, (float) y, (float) z));
        }
        private EulerAngle angle(int i) {
            Rotations r = rot(i);
            return new EulerAngle(Math.toRadians(r.x()), Math.toRadians(r.y()), Math.toRadians(r.z()));
        }
        private void angle(int i, EulerAngle a) {
            SpeciesFacets.need(a);
            rot(i, Math.toDegrees(a.getX()), Math.toDegrees(a.getY()), Math.toDegrees(a.getZ()));
        }
        private void rot(int i, Rotations r) { rot(i, r.x(), r.y(), r.z()); }

        public EulerAngle getHeadPose() { return angle(0); }
        public void setHeadPose(EulerAngle a) { angle(0, a); }
        public EulerAngle getBodyPose() { return angle(1); }
        public void setBodyPose(EulerAngle a) { angle(1, a); }
        public EulerAngle getLeftArmPose() { return angle(2); }
        public void setLeftArmPose(EulerAngle a) { angle(2, a); }
        public EulerAngle getRightArmPose() { return angle(3); }
        public void setRightArmPose(EulerAngle a) { angle(3, a); }
        public EulerAngle getLeftLegPose() { return angle(4); }
        public void setLeftLegPose(EulerAngle a) { angle(4, a); }
        public EulerAngle getRightLegPose() { return angle(5); }
        public void setRightLegPose(EulerAngle a) { angle(5, a); }
        public Rotations getHeadRotations() { return rot(0); }
        public void setHeadRotations(Rotations r) { rot(0, r); }
        public Rotations getBodyRotations() { return rot(1); }
        public void setBodyRotations(Rotations r) { rot(1, r); }
        public Rotations getLeftArmRotations() { return rot(2); }
        public void setLeftArmRotations(Rotations r) { rot(2, r); }
        public Rotations getRightArmRotations() { return rot(3); }
        public void setRightArmRotations(Rotations r) { rot(3, r); }
        public Rotations getLeftLegRotations() { return rot(4); }
        public void setLeftLegRotations(Rotations r) { rot(4, r); }
        public Rotations getRightLegRotations() { return rot(5); }
        public void setRightLegRotations(Rotations r) { rot(5, r); }

        public boolean isSmall() { return nbt.bool("Small"); }
        public void setSmall(boolean v) { nbt.write("Small", v); }
        public boolean hasArms() { return nbt.bool("ShowArms"); }
        public void setArms(boolean v) { nbt.write("ShowArms", v); }
        public boolean hasBasePlate() { return !nbt.bool("NoBasePlate"); }
        public void setBasePlate(boolean v) { nbt.write("NoBasePlate", !v); }
        public boolean isMarker() { return nbt.bool("Marker"); }
        public void setMarker(boolean v) { nbt.write("Marker", v); }
        public boolean isVisible() { return !nbt.bool("Invisible"); }
        public void setVisible(boolean v) { nbt.write("Invisible", !v); }
        public boolean isInvisible() { return !isVisible(); }
        public void setInvisible(boolean v) { nbt.write("Invisible", v); }

        /** Номер слота в пакете снаряжения: так Rust читает биты {@code DisabledSlots}. */
        private static int bit(EquipmentSlot slot) {
            return switch (SpeciesFacets.need(slot)) {
                case HAND -> 0;
                case OFF_HAND -> 1;
                case FEET -> 2;
                case LEGS -> 3;
                case CHEST -> 4;
                case HEAD -> 5;
                default -> 31;
            };
        }
        private static int all(EquipmentSlot s) { return 1 << bit(s) | 1 << bit(s) + 8 | 1 << bit(s) + 16; }
        private int disabled() { return nbt.i("DisabledSlots"); }

        public boolean isSlotDisabled(EquipmentSlot slot) { return (disabled() & 1 << bit(slot)) != 0; }
        public Set<EquipmentSlot> getDisabledSlots() {
            Set<EquipmentSlot> out = new HashSet<>();
            for (EquipmentSlot s : new EquipmentSlot[] {EquipmentSlot.HAND, EquipmentSlot.OFF_HAND, EquipmentSlot.FEET,
                    EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD}) {
                if (isSlotDisabled(s)) out.add(s);
            }
            return out;
        }
        public void setDisabledSlots(EquipmentSlot... slots) {
            int v = 0;
            for (EquipmentSlot s : slots) v |= all(s);
            nbt.write("DisabledSlots", v);
        }
        public void addDisabledSlots(EquipmentSlot... slots) {
            int v = disabled();
            for (EquipmentSlot s : slots) v |= all(s);
            nbt.write("DisabledSlots", v);
        }
        public void removeDisabledSlots(EquipmentSlot... slots) {
            int v = disabled();
            for (EquipmentSlot s : slots) v &= ~all(s);
            nbt.write("DisabledSlots", v);
        }
        public void addEquipmentLock(EquipmentSlot slot, ArmorStand.LockType type) {
            nbt.write("DisabledSlots", disabled() | 1 << bit(slot) + type.ordinal() * 8);
        }
        public void removeEquipmentLock(EquipmentSlot slot, ArmorStand.LockType type) {
            nbt.write("DisabledSlots", disabled() & ~(1 << bit(slot) + type.ordinal() * 8));
        }
        public boolean hasEquipmentLock(EquipmentSlot slot, ArmorStand.LockType type) {
            return (disabled() & 1 << bit(slot) + type.ordinal() * 8) != 0;
        }
    }

    /** {@code EntityEquipment} стойки: шансов выпадения у неё нет, вещи роняются всегда. */
    static final class StandGear {
        private static final EquipmentSlot[] ARMOR = {
            EquipmentSlot.FEET, EquipmentSlot.LEGS, EquipmentSlot.CHEST, EquipmentSlot.HEAD};
        private final StandFacet stand;

        StandGear(StandFacet stand) { this.stand = stand; }

        public org.bukkit.entity.Entity getHolder() { return stand.c.api.get(); }
        public ItemStack getItem(EquipmentSlot slot) { return stand.gear(slot); }
        public void setItem(EquipmentSlot slot, ItemStack item) { stand.gear(slot, item); }
        public void setItem(EquipmentSlot slot, ItemStack item, boolean silent) { stand.gear(slot, item); }
        public ItemStack getItemInMainHand() { return stand.gear(EquipmentSlot.HAND); }
        public void setItemInMainHand(ItemStack i) { stand.gear(EquipmentSlot.HAND, i); }
        public void setItemInMainHand(ItemStack i, boolean silent) { setItemInMainHand(i); }
        public ItemStack getItemInOffHand() { return stand.gear(EquipmentSlot.OFF_HAND); }
        public void setItemInOffHand(ItemStack i) { stand.gear(EquipmentSlot.OFF_HAND, i); }
        public void setItemInOffHand(ItemStack i, boolean silent) { setItemInOffHand(i); }
        public ItemStack getItemInHand() { return getItemInMainHand(); }
        public void setItemInHand(ItemStack i) { setItemInMainHand(i); }
        public ItemStack getHelmet() { return stand.getHelmet(); }
        public void setHelmet(ItemStack i) { stand.setHelmet(i); }
        public void setHelmet(ItemStack i, boolean silent) { stand.setHelmet(i); }
        public ItemStack getChestplate() { return stand.getChestplate(); }
        public void setChestplate(ItemStack i) { stand.setChestplate(i); }
        public void setChestplate(ItemStack i, boolean silent) { stand.setChestplate(i); }
        public ItemStack getLeggings() { return stand.getLeggings(); }
        public void setLeggings(ItemStack i) { stand.setLeggings(i); }
        public void setLeggings(ItemStack i, boolean silent) { stand.setLeggings(i); }
        public ItemStack getBoots() { return stand.getBoots(); }
        public void setBoots(ItemStack i) { stand.setBoots(i); }
        public void setBoots(ItemStack i, boolean silent) { stand.setBoots(i); }
        public ItemStack[] getArmorContents() {
            ItemStack[] out = new ItemStack[ARMOR.length];
            for (int i = 0; i < out.length; i++) out[i] = stand.gear(ARMOR[i]);
            return out;
        }
        public void setArmorContents(ItemStack[] items) {
            for (int i = 0; i < ARMOR.length; i++) {
                stand.gear(ARMOR[i], items != null && i < items.length ? items[i] : null);
            }
        }
        public void clear() {
            setArmorContents(null);
            setItemInMainHand(null);
            setItemInOffHand(null);
        }

        private static IllegalArgumentException noChance() {
            return new IllegalArgumentException("Cannot set drop chance for non-Mob entity");
        }
        public float getDropChance(EquipmentSlot slot) { return 1; }
        public void setDropChance(EquipmentSlot slot, float chance) { throw noChance(); }
        public float getItemInHandDropChance() { return 1; }
        public void setItemInHandDropChance(float chance) { throw noChance(); }
        public float getItemInMainHandDropChance() { return 1; }
        public void setItemInMainHandDropChance(float chance) { throw noChance(); }
        public float getItemInOffHandDropChance() { return 1; }
        public void setItemInOffHandDropChance(float chance) { throw noChance(); }
        public float getHelmetDropChance() { return 1; }
        public void setHelmetDropChance(float chance) { throw noChance(); }
        public float getChestplateDropChance() { return 1; }
        public void setChestplateDropChance(float chance) { throw noChance(); }
        public float getLeggingsDropChance() { return 1; }
        public void setLeggingsDropChance(float chance) { throw noChance(); }
        public float getBootsDropChance() { return 1; }
        public void setBootsDropChance(float chance) { throw noChance(); }
    }

    /** {@code CraftHanging}: направление рамки или картины. */
    abstract static class HangingFacet extends Facet {
        /** {@code Direction.get3DDataValue}. */
        static final BlockFace[] FACES = {
            BlockFace.DOWN, BlockFace.UP, BlockFace.NORTH, BlockFace.SOUTH, BlockFace.WEST, BlockFace.EAST};
        private final String key;
        private final int first;

        /** {@code first} — первая допустимая сторона: картины не висят на полу и потолке. */
        HangingFacet(Ctx c, String key, int first) {
            super(c);
            this.key = key;
            this.first = first;
        }
        public BlockFace getFacing() { return FACES[Math.clamp(nbt.i(key), 0, 5)]; }
        public BlockFace getAttachedFace() { return getFacing().getOppositeFace(); }
        public void setFacingDirection(BlockFace face) { setFacingDirection(face, false); }
        public boolean setFacingDirection(BlockFace face, boolean force) {
            int at = java.util.Arrays.asList(FACES).indexOf(SpeciesFacets.need(face));
            if (at < first) throw new IllegalArgumentException(face + " is not a valid facing direction");
            return hang("face " + at, force);
        }
        final boolean hang(String what, boolean force) {
            return request("entity hang " + c.id + " " + what + (force ? " 1" : " 0")).equals("1");
        }
    }

    static final class FrameFacet extends HangingFacet {
        FrameFacet(Ctx c) { super(c, "Facing", 0); }
        public ItemStack getItem() {
            ItemStack out = item(nbt.read().get("cw.item"));
            return out == null ? new ItemStack(org.bukkit.Material.AIR) : out;
        }
        public void setItem(ItemStack stack) { nbt.write("cw.item", item(stack)); }
        public void setItem(ItemStack stack, boolean playSound) { setItem(stack); }
        public Rotation getRotation() { return SpeciesFacets.at(Rotation.values(), nbt.i("ItemRotation")); }
        public void setRotation(Rotation r) { nbt.write("ItemRotation", SpeciesFacets.need(r).ordinal()); }
        public float getItemDropChance() { return nbt.f("ItemDropChance"); }
        public void setItemDropChance(float chance) {
            if (chance < 0 || chance > 1) throw new IllegalArgumentException("Chance outside range [0, 1]");
            nbt.write("ItemDropChance", chance);
        }
        public boolean isVisible() { return !nbt.bool("Invisible"); }
        public void setVisible(boolean v) { nbt.write("Invisible", !v); }
        public boolean isFixed() { return nbt.bool("Fixed"); }
        public void setFixed(boolean v) { nbt.write("Fixed", v); }
    }

    static final class PaintingFacet extends HangingFacet {
        PaintingFacet(Ctx c) { super(c, "facing", 2); }
        public boolean setArt(org.bukkit.Art art) { return setArt(art, false); }
        public boolean setArt(org.bukkit.Art art, boolean force) {
            return hang("art " + org.bukkit.Registry.ART.getKeyOrThrow(SpeciesFacets.need(art)), force);
        }
        public org.bukkit.Art getArt() { return SpeciesFacets.registry(org.bukkit.Registry.ART, nbt.s("variant")); }
    }

    static final class ItemFacet extends Facet {
        /** {@code ItemEntity}: задержка «не поднять никогда». */
        private static final int NO_PICKUP = 32767;

        ItemFacet(Ctx c) { super(c); }
        private final SlotMirrors mirrors = new SlotMirrors(1, new SlotMirrors.Port() {
            @Override public String read(int slot) {
                return nbt.read().get("cw.item") instanceof String line ? line : "";
            }
            @Override public void write(int slot, String line) { nbt.write("cw.item", line.equals("-") ? "" : line); }
        });
        /** {@code CraftItem.getItemStack}: правка стопки меняет лежащий предмет. */
        public ItemStack getItemStack() {
            return mirrors.get(0, nbt.read().get("cw.item") instanceof String line ? line : "");
        }
        public void setItemStack(ItemStack stack) { mirrors.detach(0); nbt.write("cw.item", item(SpeciesFacets.need(stack))); }
        public int getPickupDelay() { return nbt.i("PickupDelay"); }
        public void setPickupDelay(int delay) { nbt.write("PickupDelay", Math.min(delay, NO_PICKUP)); }
        public boolean canPlayerPickup() { return getPickupDelay() != NO_PICKUP; }
        public void setCanPlayerPickup(boolean can) { nbt.write("PickupDelay", can ? 0 : NO_PICKUP); }
        public int getTicksLived() { return nbt.i("Age"); }
        public void setTicksLived(int ticks) {
            if (ticks <= 0) throw new IllegalArgumentException("Age value (" + ticks + ") must be greater than 0");
            nbt.write("Age", ticks);
        }
        public UUID getOwner() { return nbt.uuid("Owner"); }
        public void setOwner(UUID owner) { nbt.write("Owner", owner == null ? "" : owner.toString()); }
        public boolean isOnGround() { return nbt.bool("OnGround"); }
    }

    static final class ArrowFacet extends Facet {
        ArrowFacet(Ctx c) { super(c); }
        public double getDamage() { return nbt.d("damage"); }
        public void setDamage(double damage) {
            if (damage < 0) throw new IllegalArgumentException("Damage value must be positive");
            nbt.write("damage", damage);
        }
        public boolean isCritical() { return nbt.bool("crit"); }
        public void setCritical(boolean v) { nbt.write("crit", v); }
        public int getPierceLevel() { return nbt.i("PierceLevel"); }
        public void setPierceLevel(int level) {
            if (level < 0 || level > 127) throw new IllegalArgumentException("level must be in [0, 127]");
            nbt.write("PierceLevel", level);
        }
        public int getKnockbackStrength() { return nbt.i("cw.punch"); }
        public void setKnockbackStrength(int level) { nbt.write("cw.punch", level); }
        public AbstractArrow.PickupStatus getPickupStatus() {
            return SpeciesFacets.at(AbstractArrow.PickupStatus.values(), nbt.i("pickup"));
        }
        /** Rust различает только «поднимается» и «только креатив». */
        public void setPickupStatus(AbstractArrow.PickupStatus status) {
            nbt.write("pickup", SpeciesFacets.need(status).ordinal());
        }
        public boolean isInBlock() { return nbt.bool("inGround"); }
        public boolean isOnGround() { return isInBlock(); }
        public int getLifetimeTicks() { return nbt.i("life"); }
        public void setLifetimeTicks(int ticks) { nbt.write("life", ticks); }
        public int getFireTicks() { return nbt.i("Fire"); }
        public void setFireTicks(int ticks) { nbt.write("Fire", Math.max(0, ticks)); }
        public ItemStack getItem() { return item(nbt.read().get("cw.item")); }
        public ItemStack getItemStack() { return getItem(); }
        public void setItem(ItemStack stack) { nbt.write("cw.item", item(stack)); }
        public void setItemStack(ItemStack stack) { setItem(stack); }
        public ItemStack getWeapon() { return item(nbt.read().get("cw.weapon")); }
        public void setWeapon(ItemStack stack) { nbt.write("cw.weapon", item(SpeciesFacets.need(stack))); }
    }

    static final class TridentFacet extends Facet {
        TridentFacet(Ctx c) { super(c); }
        public int getLoyaltyLevel() { return nbt.i("cw.loyalty"); }
        public void setLoyaltyLevel(int level) {
            if (level < 0 || level > 127) throw new IllegalArgumentException("level must be in [0, 127]");
            nbt.write("cw.loyalty", level);
        }
        public boolean hasDealtDamage() { return nbt.bool("DealtDamage"); }
        public void setHasDealtDamage(boolean v) { nbt.write("DealtDamage", v); }
    }

    static final class TntFacet extends Facet {
        TntFacet(Ctx c) { super(c); }
        public int getFuseTicks() { return nbt.i("fuse"); }
        public void setFuseTicks(int ticks) { nbt.write("fuse", ticks); }
    }

    static final class CloudFacet extends Facet {
        CloudFacet(Ctx c) { super(c); }
        public float getRadius() { return nbt.f("Radius"); }
        public void setRadius(float r) { nbt.write("Radius", r); }
        public float getRadiusOnUse() { return nbt.f("RadiusOnUse"); }
        public void setRadiusOnUse(float r) { nbt.write("RadiusOnUse", r); }
        public float getRadiusPerTick() { return nbt.f("RadiusPerTick"); }
        public void setRadiusPerTick(float r) { nbt.write("RadiusPerTick", r); }
        public int getDuration() { return nbt.i("Duration"); }
        public void setDuration(int d) { nbt.write("Duration", d); }
        public int getWaitTime() { return nbt.i("WaitTime"); }
        public void setWaitTime(int t) { nbt.write("WaitTime", t); }
        public int getReapplicationDelay() { return nbt.i("ReapplicationDelay"); }
        public void setReapplicationDelay(int t) { nbt.write("ReapplicationDelay", t); }
        public int getDurationOnUse() { return nbt.i("DurationOnUse"); }
        public void setDurationOnUse(int t) { nbt.write("DurationOnUse", t); }
        public int getTicksLived() { return nbt.i("Age"); }
    }

    static final class FallingFacet extends Facet {
        FallingFacet(Ctx c) { super(c); }
        public BlockData getBlockData() { return Bukkit.createBlockData(nbt.s("cw.block")); }
        public org.bukkit.Material getMaterial() { return getBlockData().getMaterial(); }
        public int getTicksLived() { return nbt.i("Time"); }
        public void setTicksLived(int ticks) { nbt.write("Time", ticks); }
        public void setBlockData(BlockData data) { nbt.write("cw.block", data.getAsString()); }
        public boolean getDropItem() { return nbt.bool("DropItem"); }
        public void setDropItem(boolean v) { nbt.write("DropItem", v); }
        public boolean getCancelDrop() { return nbt.bool("CancelDrop"); }
        public void setCancelDrop(boolean v) { nbt.write("CancelDrop", v); }
        public boolean canHurtEntities() { return nbt.bool("HurtEntities"); }
        public void setHurtEntities(boolean v) { nbt.write("HurtEntities", v); }
        public float getDamagePerBlock() { return nbt.f("FallHurtAmount"); }
        public void setDamagePerBlock(float v) {
            nbt.write("FallHurtAmount", v);
            if (v > 0) setHurtEntities(true);
        }
        public int getMaxDamage() { return nbt.i("FallHurtMax"); }
        public void setMaxDamage(int v) {
            nbt.write("FallHurtMax", v);
            if (v > 0) setHurtEntities(true);
        }
        public boolean doesAutoExpire() { return nbt.bool("Paper.AutoExpire"); }
        public void shouldAutoExpire(boolean v) { nbt.write("Paper.AutoExpire", v); }
    }

    static final class SignalFacet extends Facet {
        SignalFacet(Ctx c) { super(c); }
        public Location getTargetLocation() {
            List<?> p = nbt.list("cw.target");
            return p.size() == 3
                    ? new Location(c.world().api, ((Number) p.get(0)).doubleValue(),
                            ((Number) p.get(1)).doubleValue(), ((Number) p.get(2)).doubleValue())
                    : null;
        }
        public void setTargetLocation(Location l) {
            SpeciesFacets.need(l);
            nbt.write("cw.target", List.of(l.getX(), l.getY(), l.getZ()), "cw.life", 0);
        }
        public void setTargetLocation(Location l, boolean update) { setTargetLocation(l); }
        public boolean getDropItem() { return nbt.bool("cw.drop"); }
        public void setDropItem(boolean v) { nbt.write("cw.drop", v); }
        public int getDespawnTimer() { return nbt.i("cw.life"); }
        public void setDespawnTimer(int t) { nbt.write("cw.life", t); }
        public ItemStack getItem() { return item(nbt.read().get("cw.item")); }
        public void setItem(ItemStack stack) { nbt.write("cw.item", item(stack)); }
    }

    static final class HookFacet extends Facet {
        HookFacet(Ctx c) { super(c); }
        public int getWaitTime() { return nbt.i("cw.lured"); }
        public void setWaitTime(int t) { nbt.write("cw.lured", t); }
        public int getTimeUntilBite() { return nbt.i("cw.hooked_time"); }
        public void setTimeUntilBite(int t) { nbt.write("cw.hooked_time", t); }
        public boolean isInOpenWater() { return nbt.bool("cw.open_water"); }
        public Entity getHookedEntity() {
            int id = nbt.i("cw.hooked");
            return id == 0 ? null : resolve(c.world(), id);
        }
        public void setHookedEntity(Entity e) { nbt.write("cw.hooked", e == null ? 0 : e.getEntityId()); }
        public FishHook.HookState getState() {
            return switch (nbt.i("cw.mode")) {
                case 1 -> FishHook.HookState.HOOKED_ENTITY;
                case 2 -> FishHook.HookState.BOBBING;
                default -> FishHook.HookState.UNHOOKED;
            };
        }
        public void resetFishingState() { nbt.write("cw.reset", 1); }
        public boolean pullHookedEntity() { return "1".equals(request("entity hook " + c.id + " pull")); }
        public int retrieve(org.bukkit.inventory.EquipmentSlot slot) {
            if (slot != org.bukkit.inventory.EquipmentSlot.HAND && slot != org.bukkit.inventory.EquipmentSlot.OFF_HAND) {
                throw new IllegalArgumentException("Equipment slot must be a hand slot");
            }
            String r = request("entity hook " + c.id + " retrieve").trim();
            return r.isEmpty() ? 0 : Integer.parseInt(r);
        }

        private static void range(double min, double max, String what) {
            if (min < 0 || max < min) {
                throw new IllegalArgumentException("The minimum " + what + " should be >= 0 and <= the maximum");
            }
        }
        public int getMinWaitTime() { return nbt.i("cw.min_wait"); }
        public int getMaxWaitTime() { return nbt.i("cw.max_wait"); }
        public void setWaitTime(int min, int max) {
            range(min, max, "wait time");
            nbt.write("cw.min_wait", min, "cw.max_wait", max);
        }
        public void setMinWaitTime(int v) { setWaitTime(v, getMaxWaitTime()); }
        public void setMaxWaitTime(int v) { setWaitTime(getMinWaitTime(), v); }
        public int getMinLureTime() { return nbt.i("cw.min_lure"); }
        public int getMaxLureTime() { return nbt.i("cw.max_lure"); }
        public void setLureTime(int min, int max) {
            range(min, max, "lure time");
            nbt.write("cw.min_lure", min, "cw.max_lure", max);
        }
        public void setMinLureTime(int v) { setLureTime(v, getMaxLureTime()); }
        public void setMaxLureTime(int v) { setLureTime(getMinLureTime(), v); }
        public float getMinLureAngle() { return nbt.f("cw.min_angle"); }
        public float getMaxLureAngle() { return nbt.f("cw.max_angle"); }
        public void setLureAngle(float min, float max) {
            if (min > max) {
                throw new IllegalArgumentException("The minimum lure angle should be less than the maximum lure angle");
            }
            nbt.write("cw.min_angle", min, "cw.max_angle", max);
        }
        public void setMinLureAngle(float v) { setLureAngle(v, getMaxLureAngle()); }
        public void setMaxLureAngle(float v) { setLureAngle(getMinLureAngle(), v); }
        public boolean getApplyLure() { return nbt.bool("cw.apply_lure"); }
        public void setApplyLure(boolean v) { nbt.write("cw.apply_lure", v); }
        public boolean isSkyInfluenced() { return nbt.bool("cw.sky"); }
        public void setSkyInfluenced(boolean v) { nbt.write("cw.sky", v); }
        public boolean isRainInfluenced() { return nbt.bool("cw.rain"); }
        public void setRainInfluenced(boolean v) { nbt.write("cw.rain", v); }
    }

    static final class CartFacet extends Facet {
        CartFacet(Ctx c) { super(c); }
        public org.bukkit.Material getMinecartMaterial() {
            return org.bukkit.Material.matchMaterial(c.api.get().getType().getKey().toString());
        }
        public double getPushX() { return nbt.d("PushX"); }
        public double getPushZ() { return nbt.d("PushZ"); }
        public void setPushX(double v) { nbt.write("PushX", v); }
        public void setPushZ(double v) { nbt.write("PushZ", v); }
        public int getFuel() { return nbt.i("Fuel"); }
        /** {@code CraftMinecartFurnace.setFuel}. */
        public void setFuel(int fuel) {
            if (fuel < 0) {
                throw new IllegalArgumentException("ticks cannot be negative");
            }
            nbt.write("Fuel", fuel);
        }
        public void setEnabled(boolean enabled) { nbt.write("Enabled", enabled); }
        public double getDamage() { return nbt.d("cw.damage"); }
        public void setDamage(double damage) { nbt.write("cw.damage", (float) damage); }
        @SuppressWarnings({"deprecation", "removal"})
        public org.bukkit.material.MaterialData getDisplayBlock() {
            var block = ((Minecart) c.api.get()).getDisplayBlockData();
            return block == null ? new org.bukkit.material.MaterialData(org.bukkit.Material.AIR)
                    : new org.bukkit.material.MaterialData(block.getMaterial());
        }
        @SuppressWarnings({"deprecation", "removal"})
        public void setDisplayBlock(org.bukkit.material.MaterialData material) {
            ((Minecart) c.api.get()).setDisplayBlockData(
                    material == null ? null : material.getItemType().createBlockData());
        }
        public boolean isEnabled() { return nbt.bool("Enabled"); }
        public boolean isOnGround() { return nbt.bool("cw.on_ground"); }
    }

    static final class TntCartFacet extends Facet {
        TntCartFacet(Ctx c) { super(c); }
        public boolean isIgnited() { return getFuseTicks() > -1; }
        public int getFuseTicks() { return nbt.has("fuse") ? nbt.i("fuse") : -1; }
        public void setFuseTicks(int ticks) { nbt.write("fuse", ticks); }
        /** {@code MinecartTNT.primeFuse}: восемьдесят тиков. */
        public void ignite() { setFuseTicks(80); }
    }

    static final class CommandCartFacet extends Facet {
        CommandCartFacet(Ctx c) { super(c); }
        public String getCommand() { return nbt.s("Command"); }
        public void setCommand(String command) { nbt.write("Command", command == null ? "" : command); }
        public int getSuccessCount() { return nbt.i("SuccessCount"); }
        public void setSuccessCount(int n) { nbt.write("SuccessCount", n); }
    }
}
