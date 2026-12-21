package net.minecraft.world.effect;

/** NMS {@code MobEffectCategory}: категория зелья/эффекта. */
public class MobEffectCategory {
    public static final MobEffectCategory BENEFICIAL = new MobEffectCategory(1);
    public static final MobEffectCategory HARMFUL = new MobEffectCategory(0);
    public static final MobEffectCategory NEUTRAL = new MobEffectCategory(2);

    private final int id;

    private MobEffectCategory(int id) {
        this.id = id;
    }

    public int getId() {
        return this.id;
    }
}
