package net.minecraft.core;

import net.minecraft.util.StringRepresentable;

/** NMS {@code Direction} и {@code Direction.Axis}. */
public enum Direction {
    DOWN(0, -1, 0, Axis.Y),
    UP(1, 1, 0, Axis.Y),
    NORTH(2, 0, 0, Axis.Z),
    SOUTH(3, 0, 0, Axis.Z),
    WEST(4, 0, 0, Axis.X),
    EAST(5, 0, 0, Axis.X);

    private final int id;
    private final int stepX;
    private final int stepY;
    private final int stepZ;
    private final Axis axis;

    Direction(int id, int stepY, int stepZ, Axis axis) {
        this.id = id;
        this.stepX = axis == Axis.X ? (id == 5 ? 1 : -1) : 0;
        this.stepY = stepY;
        this.stepZ = axis == Axis.Z ? (id == 3 ? 1 : -1) : 0;
        this.axis = axis;
    }

    /** {@code Direction.orderedByNearest(Entity)} (CraftEngine). */
    public static Direction[] orderedByNearest(net.minecraft.world.entity.Entity entity) {
        return new Direction[] {UP, DOWN, NORTH, SOUTH, EAST, WEST};
    }

    public int get3DDataValue() {
        return this.id;
    }

    public int getStepX() {
        return this.stepX;
    }

    public int getStepY() {
        return this.stepY;
    }

    public int getStepZ() {
        return this.stepZ;
    }

    public Axis getAxis() {
        return this.axis;
    }

    public Direction getOpposite() {
        return switch (this) {
            case DOWN -> UP;
            case UP -> DOWN;
            case NORTH -> SOUTH;
            case SOUTH -> NORTH;
            case WEST -> EAST;
            case EAST -> WEST;
        };
    }

    public static Direction from3DDataValue(int id) {
        return values()[Math.floorMod(id, values().length)];
    }

    /** {@code Direction.Plane} (26.x): CraftEngine и Block-классы. */
    public enum Plane implements java.util.function.Predicate<Direction>,
            Iterable<Direction> {
        HORIZONTAL(Direction.NORTH, Direction.EAST, Direction.SOUTH, Direction.WEST),
        VERTICAL(Direction.UP, Direction.DOWN);

        private final Direction[] faces;

        Plane(Direction... faces) {
            this.faces = faces;
        }

        @Override
        public boolean test(Direction direction) {
            return direction != null && direction.getAxis().getPlane() == this;
        }

        @Override
        public java.util.Iterator<Direction> iterator() {
            return java.util.Arrays.stream(this.faces).iterator();
        }

        public java.util.stream.Stream<Direction> stream() {
            return java.util.Arrays.stream(this.faces);
        }

        public int length() {
            return this.faces.length;
        }
    }

    public enum Axis implements StringRepresentable, java.util.function.Predicate<Direction> {
        X("x"),
        Y("y"),
        Z("z");

        public static final Axis[] VALUES = values();

        private final String name;

        Axis(String name) {
            this.name = name;
        }

        public String getName() {
            return this.name;
        }

        @Override
        public String getSerializedName() {
            return this.name;
        }

        public boolean isVertical() {
            return this == Y;
        }

        public boolean isHorizontal() {
            return this != Y;
        }

        public Plane getPlane() {
            return this == Y ? Plane.VERTICAL : Plane.HORIZONTAL;
        }

        public Direction getPositive() {
            return switch (this) {
                case X -> EAST;
                case Y -> UP;
                case Z -> SOUTH;
            };
        }

        public Direction getNegative() {
            return this.getPositive().getOpposite();
        }

        public Direction[] getDirections() {
            return new Direction[] {this.getNegative(), this.getPositive()};
        }

        @Override
        public boolean test(Direction direction) {
            return direction != null && direction.getAxis() == this;
        }

        public int choose(int x, int y, int z) {
            return switch (this) {
                case X -> x;
                case Y -> y;
                case Z -> z;
            };
        }

        public double choose(double x, double y, double z) {
            return switch (this) {
                case X -> x;
                case Y -> y;
                case Z -> z;
            };
        }

        public boolean choose(boolean x, boolean y, boolean z) {
            return switch (this) {
                case X -> x;
                case Y -> y;
                case Z -> z;
            };
        }
    }
}
