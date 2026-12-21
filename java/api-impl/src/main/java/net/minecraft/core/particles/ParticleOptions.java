package net.minecraft.core.particles;

/** NMS {@code ParticleOptions} (интерфейс, как в 26.x). */
public interface ParticleOptions {
    /** {@code ParticleOptions.getType()} (CraftEngine). */
    default ParticleType getType() {
        return null;
    }

    /** {@code ParticleOptions.writeToNetwork(FriendlyByteBuf)} (CraftEngine). */
    default void writeToNetwork(net.minecraft.network.FriendlyByteBuf buffer) {
    }
}
