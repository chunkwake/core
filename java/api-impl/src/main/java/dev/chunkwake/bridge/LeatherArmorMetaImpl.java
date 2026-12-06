package dev.chunkwake.bridge;

import org.bukkit.Color;
import org.bukkit.Material;
import org.bukkit.inventory.meta.LeatherArmorMeta;

/** Мета кожаной брони: цвет плюс trim/durability из {@link ArmorMetaImpl}. */
final class LeatherArmorMetaImpl extends ArmorMetaImpl implements LeatherArmorMeta {
    LeatherArmorMetaImpl(StackImpl.Data data, Material type) {
        super(data, type);
    }

    @Override
    public LeatherArmorMetaImpl clone() {
        return new LeatherArmorMetaImpl(data.copy(), type);
    }

    @Override
    public Color getColor() {
        return data.dyedColor == null ? null : Color.fromRGB(data.dyedColor);
    }

    @Override
    public void setColor(Color color) {
        data.dyedColor = color == null ? null : color.asRGB();
    }

    @Override
    public boolean isDyed() {
        return data.dyedColor != null;
    }
}
