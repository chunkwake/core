package net.minecraft.world.phys.shapes;

import java.util.EnumMap;
import java.util.Map;
import net.minecraft.core.Direction;

/** NMS {@code Shapes}: фабрика форм (заглушка; Chunkwake не считает формы). */
public final class Shapes {
    public static final double EPSILON = 1.0E-7;
    public static final double BIG_EPSILON = 1.0E-6;
    public static final VoxelShape INFINITY = VoxelShape.EMPTY;
    private static final VoxelShape EMPTY = VoxelShape.EMPTY;
    private static final VoxelShape BLOCK = VoxelShape.EMPTY;

    private Shapes() {
    }

    public static VoxelShape empty() {
        return EMPTY;
    }

    public static VoxelShape block() {
        return BLOCK;
    }

    public static VoxelShape box(double x1, double y1, double z1, double x2, double y2,
            double z2) {
        return VoxelShape.EMPTY;
    }

    public static VoxelShape create(double x1, double y1, double z1, double x2, double y2,
            double z2) {
        return VoxelShape.EMPTY;
    }

    public static VoxelShape create(net.minecraft.world.phys.AABB box) {
        return VoxelShape.EMPTY;
    }

    public static VoxelShape or(VoxelShape first, VoxelShape second) {
        return first == null ? VoxelShape.EMPTY : first;
    }

    public static VoxelShape or(VoxelShape first, VoxelShape... others) {
        return first == null ? VoxelShape.EMPTY : first;
    }

    public static VoxelShape join(VoxelShape first, VoxelShape second, BooleanOp op) {
        return first == null ? VoxelShape.EMPTY : first;
    }

    public static VoxelShape joinUnoptimized(VoxelShape first, VoxelShape second, BooleanOp op) {
        return join(first, second, op);
    }

    public static boolean joinIsNotEmpty(VoxelShape first, VoxelShape second, BooleanOp op) {
        return false;
    }

    public static double collide(Direction.Axis axis, net.minecraft.world.phys.AABB box,
            Iterable<VoxelShape> shapes, double distance) {
        return distance;
    }

    public static boolean blockOccludes(VoxelShape first, VoxelShape second, Direction direction) {
        return false;
    }

    public static boolean mergedFaceOccludes(VoxelShape first, VoxelShape second,
            Direction direction) {
        return false;
    }

    public static boolean faceShapeOccludes(VoxelShape first, VoxelShape second) {
        return false;
    }

    public static boolean equal(VoxelShape first, VoxelShape second) {
        return first == second;
    }

    private static Map<Direction.Axis, VoxelShape> axes(VoxelShape shape) {
        Map<Direction.Axis, VoxelShape> map = new EnumMap<>(Direction.Axis.class);
        for (Direction.Axis axis : Direction.Axis.VALUES) {
            map.put(axis, shape == null ? VoxelShape.EMPTY : shape);
        }
        return map;
    }

    private static Map<Direction, VoxelShape> directions(VoxelShape shape) {
        Map<Direction, VoxelShape> map = new EnumMap<>(Direction.class);
        for (Direction direction : Direction.values()) {
            map.put(direction, shape == null ? VoxelShape.EMPTY : shape);
        }
        return map;
    }

    public static Map<Direction.Axis, VoxelShape> rotateHorizontalAxis(VoxelShape shape) {
        return axes(shape);
    }

    public static Map<Direction.Axis, VoxelShape> rotateHorizontalAxis(VoxelShape shape,
            net.minecraft.world.phys.Vec3 pivot) {
        return axes(shape);
    }

    public static Map<Direction.Axis, VoxelShape> rotateAllAxis(VoxelShape shape) {
        return axes(shape);
    }

    public static Map<Direction.Axis, VoxelShape> rotateAllAxis(VoxelShape shape,
            net.minecraft.world.phys.Vec3 pivot) {
        return axes(shape);
    }

    public static Map<Direction, VoxelShape> rotateHorizontal(VoxelShape shape) {
        return directions(shape);
    }

    public static Map<Direction, VoxelShape> rotateHorizontal(VoxelShape shape,
            com.mojang.math.OctahedralGroup group) {
        return directions(shape);
    }

    public static Map<Direction, VoxelShape> rotateHorizontal(VoxelShape shape,
            com.mojang.math.OctahedralGroup group, net.minecraft.world.phys.Vec3 pivot) {
        return directions(shape);
    }

    public static Map<Direction, VoxelShape> rotateAll(VoxelShape shape) {
        return directions(shape);
    }

    public static Map<Direction, VoxelShape> rotateAll(VoxelShape shape,
            net.minecraft.world.phys.Vec3 pivot) {
        return directions(shape);
    }

    public static Map<Direction, VoxelShape> rotateAll(VoxelShape shape,
            com.mojang.math.OctahedralGroup group, net.minecraft.world.phys.Vec3 pivot) {
        return directions(shape);
    }

    public static VoxelShape rotate(VoxelShape shape, com.mojang.math.OctahedralGroup group) {
        return shape;
    }

    public static VoxelShape rotate(VoxelShape shape, com.mojang.math.OctahedralGroup group,
            net.minecraft.world.phys.Vec3 pivot) {
        return shape;
    }
}
