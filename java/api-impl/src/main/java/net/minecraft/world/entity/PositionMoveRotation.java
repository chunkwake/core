package net.minecraft.world.entity;

import net.minecraft.world.phys.Vec3;

/** NMS {@code PositionMoveRotation}: позиция + скорость + повороты. */
public final class PositionMoveRotation {
    private final Vec3 position;
    private final Vec3 deltaMovement;
    private final float yRot;
    private final float xRot;

    public PositionMoveRotation(Vec3 position, Vec3 deltaMovement, float yRot, float xRot) {
        this.position = position;
        this.deltaMovement = deltaMovement;
        this.yRot = yRot;
        this.xRot = xRot;
    }

    public Vec3 position() {
        return this.position;
    }

    public Vec3 deltaMovement() {
        return this.deltaMovement;
    }

    public float yRot() {
        return this.yRot;
    }

    public float xRot() {
        return this.xRot;
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof PositionMoveRotation that
                && java.util.Objects.equals(this.position, that.position)
                && java.util.Objects.equals(this.deltaMovement, that.deltaMovement)
                && Float.compare(this.yRot, that.yRot) == 0
                && Float.compare(this.xRot, that.xRot) == 0;
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.position, this.deltaMovement, this.yRot, this.xRot);
    }
}
