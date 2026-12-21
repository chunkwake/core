package net.minecraft.world.effect;

/** NMS {@code MobEffect} (CraftEngine). */
public class MobEffect {
    private final MobEffectCategory category;
    private final int color;

    public MobEffect() {
        this(MobEffectCategory.NEUTRAL, 0);
    }

    public MobEffect(MobEffectCategory category, int color) {
        this.category = category;
        this.color = color;
    }

    public MobEffect(MobEffectCategory category, int color,
            net.minecraft.core.particles.ParticleOptions particle) {
        this(category, color);
    }

    public MobEffectCategory getCategory() {
        return this.category;
    }

    public int getColor() {
        return this.color;
    }

    public boolean isBeneficial() {
        return this.category != MobEffectCategory.HARMFUL;
    }

    public boolean isInstantenous() {
        return false;
    }

    /** {@code MobEffect.addAttributeModifier(Holder, Identifier, double, Operation)}. */
    public MobEffect addAttributeModifier(
            net.minecraft.core.Holder<net.minecraft.world.entity.ai.attributes.Attribute> attribute,
            net.minecraft.resources.Identifier id, double amount,
            net.minecraft.world.entity.ai.attributes.AttributeModifier.Operation operation) {
        return this;
    }

    /** {@code MobEffect.setBlendDuration(int, int, int)} (26.3). */
    public MobEffect setBlendDuration(int min, int max, int total) {
        return this;
    }

    public MobEffect setBlendDuration(int duration) {
        return this;
    }

    /** {@code MobEffect.withSoundOnAdded(SoundEvent)} (26.3, BadOmenMobEffect). */
    public MobEffect withSoundOnAdded(net.minecraft.sounds.SoundEvent sound) {
        return this;
    }

    public MobEffect addAttributeModifier(
            net.minecraft.core.Holder<net.minecraft.world.entity.ai.attributes.Attribute> attribute,
            net.minecraft.resources.Identifier id, double amount,
            net.minecraft.world.entity.ai.attributes.AttributeModifier.Operation operation,
            net.minecraft.world.entity.ai.attributes.AttributeModifier modifier) {
        return this;
    }
}
