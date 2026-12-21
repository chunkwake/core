package net.minecraft.world.inventory;

/** NMS {@code DataSlot}: окно получает значение через get/set. */
public abstract class DataSlot {
    private int prevValue;

    public DataSlot() {
    }

    public static DataSlot standalone() {
        return new DataSlot() {
            private int value;

            @Override
            public int get() {
                return this.value;
            }

            @Override
            public void set(int value) {
                this.value = value;
            }
        };
    }

    public static DataSlot shared(int[] data, int index) {
        return new DataSlot() {
            @Override
            public int get() {
                return index >= 0 && index < data.length ? data[index] : 0;
            }

            @Override
            public void set(int value) {
                if (index >= 0 && index < data.length) {
                    data[index] = value;
                }
            }
        };
    }

    public int get() {
        return 0;
    }

    public void set(int value) {
    }

    public boolean checkAndClearUpdateFlag() {
        int value = this.get();
        boolean changed = value != this.prevValue;
        this.prevValue = value;
        return changed;
    }
}
