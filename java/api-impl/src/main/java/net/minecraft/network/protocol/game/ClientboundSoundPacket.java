package net.minecraft.network.protocol.game;

import net.minecraft.core.Holder;
import net.minecraft.network.protocol.Packet;
import net.minecraft.sounds.SoundEvent;
import net.minecraft.sounds.SoundSource;

/** NMS {@code ClientboundSoundPacket} (CraftEngine, мост ProtocolLib). */
public class ClientboundSoundPacket implements Packet {
    private Holder<SoundEvent> sound;
    private SoundSource source;
    /** Координаты в восьмых долях блока, как в пакете. */
    private int x;
    private int y;
    private int z;
    /** Id звука в реестре: {@code -1} — звук задан предметно. */
    private int soundId = -1;
    private float volume;
    private float pitch;
    private long seed;

    public ClientboundSoundPacket() {
    }

    public ClientboundSoundPacket(Holder<SoundEvent> sound, SoundSource source,
            double x, double y, double z, float volume, float pitch, long seed) {
        this.sound = sound;
        this.source = source;
        this.x = (int) (x * 8.0);
        this.y = (int) (y * 8.0);
        this.z = (int) (z * 8.0);
        this.volume = volume;
        this.pitch = pitch;
        this.seed = seed;
    }

    /** Поля пакета из сети ({@code ProtocolBridge}). */
    public ClientboundSoundPacket(int soundId, int source, int x, int y, int z, float volume,
            float pitch, long seed) {
        this.soundId = soundId;
        this.source = SoundSource.values()[source];
        this.x = x;
        this.y = y;
        this.z = z;
        this.volume = volume;
        this.pitch = pitch;
        this.seed = seed;
    }

    public Holder<SoundEvent> getSound() {
        return this.sound;
    }

    public SoundSource getSource() {
        return this.source;
    }

    public double getX() {
        return this.x / 8.0F;
    }

    public double getY() {
        return this.y / 8.0F;
    }

    public double getZ() {
        return this.z / 8.0F;
    }

    public float getVolume() {
        return this.volume;
    }

    public float getPitch() {
        return this.pitch;
    }

    public long getSeed() {
        return this.seed;
    }

    public int soundId() {
        return this.soundId;
    }

    public int source() {
        return this.source.ordinal();
    }

    public int x() {
        return this.x;
    }

    public int y() {
        return this.y;
    }

    public int z() {
        return this.z;
    }

    public float volume() {
        return this.volume;
    }

    public float pitch() {
        return this.pitch;
    }

    public long seed() {
        return this.seed;
    }
}
