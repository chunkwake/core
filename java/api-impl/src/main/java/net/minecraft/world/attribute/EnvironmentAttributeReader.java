package net.minecraft.world.attribute;

/** NMS {@code EnvironmentAttributeReader}: интерфейс (26.3). */
public interface EnvironmentAttributeReader {
    EnvironmentAttributeReader EMPTY = new EnvironmentAttributeReader() {
    };

    default <Value> Value getDimensionValue(Object attribute) {
        return null;
    }

    default <Value> Value getValue(Object attribute, net.minecraft.core.BlockPos pos) {
        return null;
    }

    default <Value> Value getValue(Object attribute, net.minecraft.world.phys.Vec3 pos) {
        return null;
    }

    default <Value> Value getValue(Object attribute, net.minecraft.world.phys.Vec3 pos,
            Object interpolator) {
        return null;
    }

    default <Value> Value getValue(net.minecraft.world.level.storage.loot.LootContext context,
            Object attribute) {
        return null;
    }
}
