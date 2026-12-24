package net.minecraft.world.entity.ai.attributes;

/** NMS {@code RangedAttribute}: значение зажато в границы. */
public class RangedAttribute extends Attribute {
    private final double minValue;
    public double maxValue;

    public RangedAttribute(String descriptionId, double defaultValue, double minValue, double maxValue) {
        super(descriptionId, defaultValue);
        if (minValue > maxValue) {
            throw new IllegalArgumentException("Minimum value cannot be bigger than maximum value!");
        }
        if (defaultValue < minValue || defaultValue > maxValue) {
            throw new IllegalArgumentException("Default value is out of range: " + defaultValue);
        }
        this.minValue = minValue;
        this.maxValue = maxValue;
    }

    public double getMinValue() {
        return this.minValue;
    }

    public double getMaxValue() {
        return this.maxValue;
    }

    @Override
    public double sanitizeValue(double value) {
        return Double.isNaN(value) ? this.minValue : Math.clamp(value, this.minValue, this.maxValue);
    }
}
