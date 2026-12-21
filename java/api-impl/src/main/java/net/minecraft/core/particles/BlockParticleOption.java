package net.minecraft.core.particles;

/** NMS-заглушка {@code BlockParticleOption} (CraftEngine). */
public class BlockParticleOption implements ParticleOptions  {
    /** Поле, которое ищет CraftEngine (getState). */
    private Object state;

    public BlockParticleOption() {
    }

    public BlockParticleOption(ParticleType type,
            net.minecraft.world.level.block.state.BlockState state) {
        this.state = state;
    }
}
