package net.minecraft.core.particles;

/** NMS-заглушка {@code SimpleParticleType} (CraftEngine/CommandAPI). */
public class SimpleParticleType implements ParticleOptions {
    private final boolean overrideLimiter;

    public SimpleParticleType() {
        this(false);
    }

    public SimpleParticleType(boolean overrideLimiter) {
        this.overrideLimiter = overrideLimiter;
    }

    public boolean overrideLimiter() {
        return this.overrideLimiter;
    }
}
