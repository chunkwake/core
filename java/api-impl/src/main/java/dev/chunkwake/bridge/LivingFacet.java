package dev.chunkwake.bridge;

import java.util.Map;
import java.util.UUID;
import org.bukkit.Bukkit;
import org.bukkit.Location;
import org.bukkit.Sound;
import org.bukkit.attribute.Attribute;
import org.bukkit.entity.Entity;
import org.bukkit.entity.LivingEntity;
import org.bukkit.entity.Player;
import org.bukkit.entity.Pose;
import org.bukkit.event.entity.EntityRegainHealthEvent;
import org.bukkit.util.Vector;

/** {@code LivingEntity}/{@code Damageable}: методы всех живых, кроме игроков. */
final class LivingFacet extends Facet implements LivingExtras {
    LivingFacet(Ctx c) {
        super(c);
    }

    // --- снаряды (ProjectileSource) ---

    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> type) {
        return launchProjectile(type, null, null);
    }

    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> type,
            org.bukkit.util.Vector velocity) {
        return launchProjectile(type, velocity, null);
    }

    public <T extends org.bukkit.entity.Projectile> T launchProjectile(Class<? extends T> type,
            org.bukkit.util.Vector velocity, java.util.function.Consumer<? super T> init) {
        return Projectiles.launch(living(), type, velocity, init);
    }

    public boolean isOnGround() { return nbt.bool("OnGround"); }
    public float getFallDistance() {
        String v = request("mob fall " + c.id);
        return v.isEmpty() ? 0 : Float.parseFloat(v);
    }
    public void setFallDistance(float distance) { request("mob fall " + c.id + " " + distance); }
    public int getTicksLived() { return nbt.i("cw.tick_count"); }
    public void setTicksLived(int ticks) {
        if (ticks <= 0) {
            throw new IllegalArgumentException("Age value (" + ticks + ") must be greater than 0");
        }
        nbt.write("cw.tick_count", ticks);
    }
    public boolean isInWater() { return nbt.bool("cw.in_water"); }
    public boolean isUnderWater() { return nbt.bool("cw.eye_in_water"); }
    public boolean isInPowderedSnow() { return nbt.bool("cw.in_powder_snow"); }

    public int getNoDamageTicks() { return nbt.i("cw.invulnerable"); }
    public void setNoDamageTicks(int ticks) { nbt.write("cw.invulnerable", Math.clamp(ticks, 0, 255)); }
    public int getMaximumNoDamageTicks() {
        return (int) EntityNbt.num(nbt.read(), "cw.invulnerable_duration", 20);
    }
    public double getAbsorptionAmount() { return nbt.d("cw.absorption"); }
    public void setHurtDirection(float direction) {
        throw new UnsupportedOperationException("Cannot set the hurt direction on a non player");
    }
    public double getLastDamage() { return nbt.d("cw.last_damage"); }
    public void setLastDamage(double damage) { nbt.write("cw.last_damage", (float) damage); }
    public int getNoActionTicks() { return nbt.i("cw.no_action"); }
    public void setNoActionTicks(int ticks) {
        if (ticks < 0) {
            throw new IllegalArgumentException("ticks must be >= 0");
        }
        nbt.write("cw.no_action", ticks);
    }
    public int getRemainingAir() { return nbt.i("Air"); }
    public void setRemainingAir(int air) { nbt.write("Air", air); }
    public int getMaximumAir() { return (int) EntityNbt.num(nbt.read(), "cw.max_air", 300); }
    public boolean isFreezeTickingLocked() { return nbt.bool("cw.freeze_locked"); }
    public boolean hasNoPhysics() { return nbt.bool("cw.no_physics"); }
    public boolean isGliding() { return (posture("") & 0x80) != 0; }

    private int posture(String change) {
        return EntityExtras.number(c.world().request("entity posture " + c.id + change).trim());
    }

    public boolean hasAI() { return !nbt.bool("cw.no_ai"); }
    public void setAI(boolean ai) { nbt.write("cw.no_ai", !ai); }
    public boolean getCanPickupItems() { return nbt.bool("cw.can_pick_up_loot"); }
    public void setCanPickupItems(boolean pickup) { nbt.write("cw.can_pick_up_loot", pickup); }
    public boolean getRemoveWhenFarAway() { return !nbt.bool("cw.persistent"); }
    public void setRemoveWhenFarAway(boolean remove) { nbt.write("cw.persistent", !remove); }
    public boolean isClimbing() { return nbt.bool("cw.climbing"); }
    public boolean isSleeping() { return living().getPose() == Pose.SLEEPING; }
    public boolean isSwimming() {
        return (posture("") & 0x10) != 0 || living().getPose() == Pose.SWIMMING;
    }
    public float getBodyYaw() { return (float) nbt.d("cw.yaw"); }
    public void setBodyYaw(float yaw) { nbt.write("cw.yaw", yaw); }
    public double getEyeHeight(boolean ignorePose) { return living().getEyeHeight(); }

    // --- поводок ---

    public boolean isLeashed() { return !nbt.compound("leash").isEmpty(); }

    public Entity getLeashHolder() {
        UUID holder = EntityNbt.uuidOf(nbt.compound("leash").get("UUID"));
        if (holder == null) {
            throw new IllegalStateException("Entity not leashed");
        }
        return Bridge.server.getEntity(holder);
    }

    public boolean setLeashHolder(Entity holder) {
        if (living() instanceof org.bukkit.entity.Wither || living() instanceof org.bukkit.entity.EnderDragon) {
            return false;
        }
        if (holder == null) {
            return false;
        }
        UUID u = holder.getUniqueId();
        return nbt.write("leash", Map.of("UUID", new int[] {
            (int) (u.getMostSignificantBits() >>> 32), (int) u.getMostSignificantBits(),
            (int) (u.getLeastSignificantBits() >>> 32), (int) u.getLeastSignificantBits()}));
    }

    // --- звуки ---

    private Sound sound(String key) {
        String name = nbt.s(key);
        var id = org.bukkit.NamespacedKey.fromString(name);
        return id == null ? null : org.bukkit.Registry.SOUNDS.get(id);
    }

    public Sound getHurtSound() { return sound("cw.sound_hurt"); }
    public Sound getHurtSound(org.bukkit.damage.DamageSource source) { return getHurtSound(); }
    public Sound getDeathSound() { return sound("cw.sound_death"); }
    public float getSoundVolume() { return nbt.f("cw.volume"); }

    // --- кто ранил, куда смотрит ---

    /** {@code lastHurtByPlayer}; в событии смерти моба в мире уже нет — берём из события. */
    public Player getKiller() {
        UUID u = DamageEvents.killerOf(living().getUniqueId());
        if (u == null) {
            u = nbt.uuid("cw.killer");
        }
        return u == null ? null : Bukkit.getPlayer(u);
    }

    private Location eye() { return living().getEyeLocation(); }

    public java.util.List<org.bukkit.block.Block> getLineOfSight(java.util.Set<org.bukkit.Material> transparent, int max) {
        return RayTracing.lineOfSight(eye(), transparent, max);
    }
    public org.bukkit.block.Block getTargetBlock(java.util.Set<org.bukkit.Material> transparent, int max) {
        return RayTracing.targetBlock(eye(), transparent, max);
    }
    public java.util.List<org.bukkit.block.Block> getLastTwoTargetBlocks(java.util.Set<org.bukkit.Material> transparent, int max) {
        return RayTracing.lastTwo(eye(), transparent, max);
    }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(double max) {
        return rayTraceBlocks(max, org.bukkit.FluidCollisionMode.NEVER);
    }
    public org.bukkit.util.RayTraceResult rayTraceBlocks(double max, org.bukkit.FluidCollisionMode fluid) {
        return RayTracing.sightBlocks(eye(), max, fluid);
    }
    public org.bukkit.block.Block getTargetBlockExact(int max) {
        return getTargetBlockExact(max, org.bukkit.FluidCollisionMode.NEVER);
    }
    public org.bukkit.block.Block getTargetBlockExact(int max, org.bukkit.FluidCollisionMode fluid) {
        var hit = rayTraceBlocks(max, fluid);
        return hit == null ? null : hit.getHitBlock();
    }
    public org.bukkit.block.BlockFace getTargetBlockFace(int max, org.bukkit.FluidCollisionMode fluid) {
        var hit = rayTraceBlocks(max, fluid);
        return hit == null ? null : hit.getHitBlockFace();
    }
    public org.bukkit.util.RayTraceResult rayTraceEntities(int max, boolean ignoreBlocks) {
        return RayTracing.sightEntities(living(), eye(), max, ignoreBlocks);
    }
    public Entity getTargetEntity(int max, boolean ignoreBlocks) {
        var hit = rayTraceEntities(max, ignoreBlocks);
        return hit == null ? null : hit.getHitEntity();
    }
    public boolean hasLineOfSight(Entity other) {
        double up = other instanceof LivingEntity l ? l.getEyeHeight() : other.getHeight() * 0.85;
        return RayTracing.clearPath(eye(), other.getLocation().add(0, up, 0));
    }
    public boolean hasLineOfSight(Location location) { return RayTracing.clearPath(eye(), location); }

    // --- действия ---

    public void swingMainHand() { request("entity swing " + c.id + " 0"); }
    public void swingOffHand() { request("entity swing " + c.id + " 3"); }
    public void playHurtAnimation(float yaw) { request("entity hurtanim " + c.id + " " + yaw); }

    public void attack(Entity target) {
        if (target == null) {
            throw new IllegalArgumentException("target cannot be null");
        }
        swingMainHand();
        request("entity attack " + c.id + " " + target.getEntityId());
    }

    public void heal(double amount) { heal(amount, EntityRegainHealthEvent.RegainReason.CUSTOM); }

    public void setMaxHealth(double health) {
        var max = living().getAttribute(Attribute.MAX_HEALTH);
        if (max != null) {
            max.setBaseValue(health);
            if (living().getHealth() > health) {
                living().setHealth(health);
            }
        }
    }

    public void resetMaxHealth() {
        var max = living().getAttribute(Attribute.MAX_HEALTH);
        if (max != null) {
            setMaxHealth(max.getDefaultValue());
        }
    }

    /** {@code Mob}: цель, взгляд, агрессия. */
    static final class MobFacet extends Facet {
        MobFacet(Ctx c) {
            super(c);
        }

        public void setMaximumNoDamageTicks(int ticks) {
            nbt.write("cw.invulnerable_duration", Math.clamp(ticks, 0, 255));
        }
        /** Как Paper: не выше атрибута {@code max_absorption}. */
        public void setAbsorptionAmount(double amount) {
            if (!(amount >= 0) || Double.isInfinite(amount)) {
                throw new IllegalArgumentException("amount < 0 or non-finite");
            }
            var max = ((LivingEntity) c.api.get()).getAttribute(Attribute.MAX_ABSORPTION);
            nbt.write("cw.absorption", (float) Math.min(amount, max == null ? 0 : max.getValue()));
        }
        public void setKiller(Player killer) {
            nbt.write("cw.killer", killer == null ? "" : killer.getUniqueId().toString());
        }
        public void setMaximumAir(int ticks) { nbt.write("cw.max_air", ticks); }
        public void lockFreezeTicks(boolean locked) { nbt.write("cw.freeze_locked", locked); }
        public void setNoPhysics(boolean noPhysics) { nbt.write("cw.no_physics", noPhysics); }
        public void setGliding(boolean gliding) {
            c.world().request("entity posture " + c.id + " 128 " + (gliding ? 1 : 0));
        }
        public void setSwimming(boolean swimming) {
            c.world().request("entity posture " + c.id + " 16 " + (swimming ? 1 : 0));
        }

        public void setPose(Pose pose, boolean fixed) {
            if (pose == null) {
                throw new IllegalArgumentException("Pose cannot be null");
            }
            nbt.write("cw.pose", pose.ordinal());
        }

        public LivingEntity getTarget() {
            UUID u = nbt.uuid("cw.target");
            if (u == null) {
                return null;
            }
            Player p = Bukkit.getPlayer(u);
            return p != null ? p : Bridge.server.getEntity(u) instanceof LivingEntity l ? l : null;
        }

        /** Как {@code CraftMob.setTarget}: событие с причиной {@code CUSTOM} и отмена. */
        public void setTarget(LivingEntity target) {
            var event = new org.bukkit.event.entity.EntityTargetLivingEntityEvent(living(), target,
                    org.bukkit.event.entity.EntityTargetEvent.TargetReason.CUSTOM);
            Bukkit.getPluginManager().callEvent(event);
            if (event.isCancelled()) {
                return;
            }
            LivingEntity next = event.getTarget() instanceof LivingEntity l ? l : null;
            nbt.write("cw.target", next == null ? "" : next.getUniqueId().toString());
        }

        public boolean isAggressive() { return nbt.bool("cw.aggressive"); }
        public void setAggressive(boolean aggressive) { nbt.write("cw.aggressive", aggressive); }
        public Sound getAmbientSound() {
            var key = org.bukkit.NamespacedKey.fromString(nbt.s("cw.sound_ambient"));
            return key == null ? null : org.bukkit.Registry.SOUNDS.get(key);
        }

        public void lookAt(double x, double y, double z) {
            Location eye = living().getEyeLocation();
            float[] r = EntityFacet.facing(x - eye.getX(), y - eye.getY(), z - eye.getZ());
            living().setRotation(r[0], r[1]);
        }
        public void lookAt(Location location) { lookAt(location.getX(), location.getY(), location.getZ()); }
        public void lookAt(Entity entity) {
            lookAt(entity instanceof LivingEntity l ? l.getEyeLocation() : entity.getLocation());
        }
        /** Скорости поворота головы нет: смотрим сразу. */
        public void lookAt(double x, double y, double z, float yawSpeed, float pitchSpeed) { lookAt(x, y, z); }
        public void lookAt(Location location, float yawSpeed, float pitchSpeed) { lookAt(location); }
        public void lookAt(Entity entity, float yawSpeed, float pitchSpeed) { lookAt(entity); }
    }
}
