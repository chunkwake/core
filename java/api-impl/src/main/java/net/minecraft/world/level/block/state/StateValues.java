package net.minecraft.world.level.block.state;

import java.util.AbstractMap;
import java.util.AbstractSet;
import java.util.Iterator;
import java.util.Map;
import java.util.NoSuchElementException;
import java.util.Set;
import net.minecraft.world.level.block.state.properties.Property;

/**
 * Неизменяемая карта «свойство → значение» поверх двух массивов. Состояния
 * хранят только массивы, а карта заводится, когда её спросили: 36 тысяч готовых
 * карт занимали десятки мегабайт.
 */
final class StateValues extends AbstractMap<Property<?>, Comparable<?>> {
    private static final StateValues EMPTY = new StateValues(new Property<?>[0], new Comparable<?>[0]);

    final Property<?>[] keys;
    final Comparable<?>[] values;

    StateValues(Property<?>[] keys, Comparable<?>[] values) {
        this.keys = keys;
        this.values = values;
    }

    static StateValues copyOf(Map<Property<?>, Comparable<?>> map) {
        if (map == null || map.isEmpty()) {
            return EMPTY;
        }
        if (map instanceof StateValues ready) {
            return ready;
        }
        Property<?>[] keys = map.keySet().toArray(new Property<?>[0]);
        Comparable<?>[] values = new Comparable<?>[keys.length];
        for (int i = 0; i < keys.length; i++) {
            values[i] = map.get(keys[i]);
        }
        return new StateValues(keys, values);
    }

    /** Пары без {@code null}: билдер ванили зовёт с пустыми значениями. */
    static StateValues of(Property<?>[] keys, Comparable<?>[] values) {
        if (keys == null || values == null) {
            return EMPTY;
        }
        int size = 0;
        for (int i = 0; i < Math.min(keys.length, values.length); i++) {
            size += keys[i] != null && values[i] != null ? 1 : 0;
        }
        Property<?>[] own = new Property<?>[size];
        Comparable<?>[] held = new Comparable<?>[size];
        for (int i = 0, at = 0; at < size; i++) {
            if (keys[i] != null && values[i] != null) {
                own[at] = keys[i];
                held[at++] = values[i];
            }
        }
        return size == 0 ? EMPTY : new StateValues(own, held);
    }

    @Override
    public int size() {
        return this.keys.length;
    }

    @Override
    public Comparable<?> get(Object key) {
        for (int i = 0; i < this.keys.length; i++) {
            if (this.keys[i].equals(key)) {
                return this.values[i];
            }
        }
        return null;
    }

    @Override
    public boolean containsKey(Object key) {
        return this.get(key) != null;
    }

    @Override
    public Set<Entry<Property<?>, Comparable<?>>> entrySet() {
        return new AbstractSet<>() {
            @Override
            public int size() {
                return StateValues.this.keys.length;
            }

            @Override
            public Iterator<Entry<Property<?>, Comparable<?>>> iterator() {
                return new Iterator<>() {
                    private int at;

                    @Override
                    public boolean hasNext() {
                        return this.at < StateValues.this.keys.length;
                    }

                    @Override
                    public Entry<Property<?>, Comparable<?>> next() {
                        if (!this.hasNext()) {
                            throw new NoSuchElementException();
                        }
                        int i = this.at++;
                        return Map.entry(StateValues.this.keys[i], StateValues.this.values[i]);
                    }
                };
            }
        };
    }
}
