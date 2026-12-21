package net.minecraft.core.particles;

/** NMS-заглушка {@code ItemParticleOption} (CraftEngine). */
public class ItemParticleOption implements ParticleOptions  {
    /** Поле, которое ищет CraftEngine (getItemStack). */
    private net.minecraft.world.item.ItemStack itemStack;
    private net.minecraft.world.item.ItemStackTemplate template;

    public ItemParticleOption() {
    }

    public ItemParticleOption(ParticleType type, net.minecraft.world.item.ItemStack itemStack) {
        this.itemStack = itemStack;
    }

    /** Конструктор 26.1+ с {@code ItemStackTemplate}. */
    public ItemParticleOption(ParticleType type,
            net.minecraft.world.item.ItemStackTemplate template) {
        this.template = template;
        this.itemStack = template == null ? null : template.create();
    }
}
