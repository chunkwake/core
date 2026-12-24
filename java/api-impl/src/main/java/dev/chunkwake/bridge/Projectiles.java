package dev.chunkwake.bridge;

import java.util.concurrent.ThreadLocalRandom;
import java.util.function.Consumer;
import org.bukkit.Location;
import org.bukkit.entity.*;
import org.bukkit.util.Vector;

/** {@code CraftLivingEntity.launchProjectile}: вид, сила, разброс и точка вылета. */
final class Projectiles {
    private Projectiles() {}

    @SuppressWarnings("unchecked")
    static <T extends Projectile> T launch(LivingEntity shooter, Class<? extends T> type, Vector velocity,
            Consumer<? super T> init) {
        Location eye = shooter.getEyeLocation();
        String kind;
        EntityType view;
        double lower = 0.1;
        Vector v;
        if (Snowball.class.isAssignableFrom(type)) {
            kind = "snowball";
            view = EntityType.SNOWBALL;
            v = shoot(eye, 0, 1.5, 1);
        } else if (Egg.class.isAssignableFrom(type)) {
            kind = "egg";
            view = EntityType.EGG;
            v = shoot(eye, 0, 1.5, 1);
        } else if (EnderPearl.class.isAssignableFrom(type)) {
            kind = "ender_pearl";
            view = EntityType.ENDER_PEARL;
            v = shoot(eye, 0, 1.5, 1);
        } else if (AbstractArrow.class.isAssignableFrom(type)) {
            boolean trident = Trident.class.isAssignableFrom(type);
            kind = trident ? "trident" : TippedArrow.class.isAssignableFrom(type) ? "tipped_arrow"
                    : SpectralArrow.class.isAssignableFrom(type) ? "spectral_arrow" : "arrow";
            view = trident ? EntityType.TRIDENT
                    : kind.equals("spectral_arrow") ? EntityType.SPECTRAL_ARROW : EntityType.ARROW;
            v = shoot(eye, 0, trident ? 2.5 : 3, 1);
        } else if (ThrownPotion.class.isAssignableFrom(type)) {
            boolean lingering = LingeringPotion.class.isAssignableFrom(type);
            kind = lingering ? "lingering_potion" : "splash_potion";
            view = lingering ? EntityType.LINGERING_POTION : EntityType.SPLASH_POTION;
            v = shoot(eye, -20, 0.5, 1);
        } else if (ThrownExpBottle.class.isAssignableFrom(type)) {
            kind = "experience_bottle";
            view = EntityType.EXPERIENCE_BOTTLE;
            v = shoot(eye, -20, 0.7, 1);
        } else if (Firework.class.isAssignableFrom(type)) {
            kind = "firework_rocket";
            view = EntityType.FIREWORK_ROCKET;
            lower = 0.15;
            v = shoot(eye, 0, 1.6, 1);
        } else {
            lower = 0;
            if (WindCharge.class.isAssignableFrom(type)) {
                kind = "wind_charge";
                view = EntityType.WIND_CHARGE;
                v = shoot(eye, 0, 1.5, 1);
            } else if (LlamaSpit.class.isAssignableFrom(type)) {
                kind = "llama_spit";
                view = EntityType.LLAMA_SPIT;
                v = shoot(eye, 0, 1.5, 10);
            } else if (ShulkerBullet.class.isAssignableFrom(type)) {
                kind = "shulker_bullet";
                view = EntityType.SHULKER_BULLET;
                v = new Vector();
            } else if (SmallFireball.class.isAssignableFrom(type)) {
                kind = "small_fireball";
                view = EntityType.SMALL_FIREBALL;
                v = eye.getDirection().multiply(0.1);
            } else if (type == Fireball.class || LargeFireball.class.isAssignableFrom(type)) {
                kind = "fireball";
                view = EntityType.FIREBALL;
                v = eye.getDirection().multiply(0.1);
            } else {
                throw new IllegalArgumentException("Projectile (" + type.getName() + ") not supported");
            }
        }
        WorldImpl world = WorldImpl.of(eye.getWorld());
        String reply = world.request("entity hold minecraft:" + kind + " " + shooter.getUniqueId() + " "
                + eye.getX() + " " + (eye.getY() - lower) + " " + eye.getZ() + " "
                + v.getX() + " " + v.getY() + " " + v.getZ()).trim();
        if (reply.isEmpty()) {
            throw new IllegalStateException("chunkwake: launchProjectile " + kind + " failed");
        }
        int id = Integer.parseInt(reply.substring(0, reply.indexOf(' ')));
        Entity shot = NonMobImpl.wrap(world, id, "minecraft:" + kind, NonMobImpl.uuidOf(id), view, shooter);
        try {
            if (velocity != null) {
                shot.setVelocity(velocity);
            }
            if (init != null) {
                init.accept((T) shot);
            }
        } finally {
            world.request("entity release " + id);
        }
        return (T) shot;
    }

    /** {@code Projectile.shootFromRotation}: направление взгляда и треугольный разброс. */
    private static Vector shoot(Location eye, float pitchOffset, double power, double spread) {
        double yaw = Math.toRadians(eye.getYaw());
        double pitch = Math.toRadians(eye.getPitch());
        Vector v = new Vector(-Math.sin(yaw) * Math.cos(pitch), -Math.sin(Math.toRadians(eye.getPitch() + pitchOffset)),
                Math.cos(yaw) * Math.cos(pitch)).normalize();
        double range = 0.0172275 * spread;
        return v.add(new Vector(triangle(range), triangle(range), triangle(range))).multiply(power);
    }

    private static double triangle(double range) {
        ThreadLocalRandom r = ThreadLocalRandom.current();
        return range * (r.nextDouble() - r.nextDouble());
    }
}
