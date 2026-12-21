package net.minecraft.world.item.context;

/** NMS {@code UseOnContext}: контекст использования предмета по блоку. */
public class UseOnContext {
    public UseOnContext() {
    }

    public UseOnContext(net.minecraft.world.level.Level level,
            net.minecraft.world.entity.player.Player player,
            net.minecraft.world.InteractionHand hand,
            net.minecraft.world.item.ItemStack itemInHand,
            net.minecraft.world.phys.BlockHitResult hitResult) {
    }

    public UseOnContext(net.minecraft.world.entity.player.Player player,
            net.minecraft.world.InteractionHand hand,
            net.minecraft.world.phys.BlockHitResult hitResult) {
    }

    public net.minecraft.world.phys.BlockHitResult getHitResult() {
        return null;
    }
}
