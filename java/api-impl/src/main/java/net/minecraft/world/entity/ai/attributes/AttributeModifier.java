package net.minecraft.world.entity.ai.attributes;

import net.minecraft.resources.Identifier;

/** NMS {@code AttributeModifier}: 26.x record (id, amount, operation). */
public final class AttributeModifier {
    public enum Operation {
        ADD_VALUE,
        ADD_MULTIPLIED_BASE,
        ADD_MULTIPLIED_TOTAL
    }

    private final Identifier id;
    private final double amount;
    private final Operation operation;

    public AttributeModifier(Identifier id, double amount, Operation operation) {
        this.id = id;
        this.amount = amount;
        this.operation = operation;
    }

    public Identifier id() {
        return this.id;
    }

    public double amount() {
        return this.amount;
    }

    public Operation operation() {
        return this.operation;
    }

    public boolean is(Identifier id) {
        return this.id != null && this.id.equals(id);
    }

    @Override
    public boolean equals(Object other) {
        return this == other || other instanceof AttributeModifier that
                && java.util.Objects.equals(this.id, that.id)
                && Double.compare(this.amount, that.amount) == 0
                && java.util.Objects.equals(this.operation, that.operation);
    }

    @Override
    public int hashCode() {
        return java.util.Objects.hash(this.id, this.amount, this.operation);
    }
}
