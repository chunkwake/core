package net.minecraft.world.effect;

/** NMS {@code MobEffectInstance} (CraftEngine). */
public class MobEffectInstance {
    private int duration;
    private int amplifier;

    public MobEffectInstance() {
    }

    public MobEffectInstance(int duration, int amplifier) {
        this.duration = duration;
        this.amplifier = amplifier;
    }

    public MobEffectInstance(net.minecraft.core.Holder<MobEffect> effect) {
    }

    public MobEffectInstance(net.minecraft.core.Holder<MobEffect> effect, int duration) {
    }

    public MobEffectInstance(net.minecraft.core.Holder<MobEffect> effect, int duration,
            int amplifier) {
        this.duration = duration;
        this.amplifier = amplifier;
    }

    public MobEffectInstance(net.minecraft.core.Holder<MobEffect> effect, int duration,
            int amplifier, boolean ambient, boolean visible, boolean showIcon) {
        this.duration = duration;
        this.amplifier = amplifier;
        this.ambient = ambient;
        this.visible = visible;
        this.showIcon = showIcon;
    }

    private boolean ambient;
    private boolean visible = true;
    private boolean showIcon = true;

    public boolean isAmbient() {
        return this.ambient;
    }

    public boolean isVisible() {
        return this.visible;
    }

    public boolean showIcon() {
        return this.showIcon;
    }

    public int getDuration() {
        return this.duration;
    }

    public int getAmplifier() {
        return this.amplifier;
    }
}
