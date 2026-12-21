package net.minecraft.network.protocol.game;

import net.minecraft.core.particles.ParticleOptions;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.Packet;

/**
 * NMS {@code ClientboundLevelParticlesPacket} (26.3, record).
 *
 * <p>Форма записи важна: EliteMobs (MagmaCore) восстанавливает пакет через
 * {@code Class.getRecordComponents()} и {@code getConstructor(Field types)}.
 */
public record ClientboundLevelParticlesPacket(
        ParticleOptions particle,
        boolean overrideLimiter,
        boolean alwaysShow,
        double x,
        double y,
        double z,
        float xDist,
        float yDist,
        float zDist,
        float xMaxSpeed,
        float yMaxSpeed,
        float zMaxSpeed,
        int count,
        RandomizationType randomizationType) implements Packet {

    public static final StreamCodec<ClientboundLevelParticlesPacket> STREAM_CODEC =
            StreamCodec.unit(null);

    /** Старый конструктор с одним {@code maxSpeed} (до 26.2). */
    public ClientboundLevelParticlesPacket(ParticleOptions particle, boolean overrideLimiter,
            boolean alwaysShow, double x, double y, double z, float xDist, float yDist,
            float zDist, float maxSpeed, int count) {
        this(particle, overrideLimiter, alwaysShow, x, y, z, xDist, yDist, zDist,
                maxSpeed, maxSpeed, maxSpeed, count, RandomizationType.DEFAULT);
    }

    public enum RandomizationType {
        DEFAULT,
        ALTERNATIVE,
        ALTERNATIVE_WITH_SPEED;

        public static final StreamCodec<RandomizationType> STREAM_CODEC =
                StreamCodec.unit(DEFAULT);

        public boolean isAlternative() {
            return this != DEFAULT;
        }
    }
}
