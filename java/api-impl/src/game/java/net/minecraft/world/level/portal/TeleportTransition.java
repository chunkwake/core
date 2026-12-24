package net.minecraft.world.level.portal;

public record TeleportTransition(net.minecraft.server.level.ServerLevel newLevel,
        net.minecraft.world.phys.Vec3 position, net.minecraft.world.phys.Vec3 deltaMovement,
        float yRot, float xRot, boolean missingRespawnBlock, boolean asPassenger,
        java.util.Set<net.minecraft.world.entity.Relative> relatives,
        PostTeleportTransition postTeleportTransition) {
    public interface PostTeleportTransition {
        void onTransition(net.minecraft.world.entity.Entity entity);
    }
}
