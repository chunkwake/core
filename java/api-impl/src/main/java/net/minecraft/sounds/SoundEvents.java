package net.minecraft.sounds;

/** NMS {@code SoundEvents}: используемые CE звуки. */
public final class SoundEvents {
    public static final SoundEvent EMPTY =
            new SoundEvent(net.minecraft.resources.Identifier.parse("minecraft:intentionally_empty"));
    public static final SoundEvent TOTEM_USE =
            new SoundEvent(net.minecraft.resources.Identifier.parse("minecraft:item.totem.use"));
    public static final SoundEvent APPLY_EFFECT_BAD_OMEN =
            new SoundEvent(net.minecraft.resources.Identifier.parse("minecraft:item.ominous_bottle.dispose"));
    public static final SoundEvent APPLY_EFFECT_TRIAL_OMEN =
            new SoundEvent(net.minecraft.resources.Identifier.parse("minecraft:item.ominous_bottle.dispose"));
    public static final SoundEvent APPLY_EFFECT_RAID_OMEN =
            new SoundEvent(net.minecraft.resources.Identifier.parse("minecraft:item.ominous_bottle.dispose"));

    private SoundEvents() {
    }
}
