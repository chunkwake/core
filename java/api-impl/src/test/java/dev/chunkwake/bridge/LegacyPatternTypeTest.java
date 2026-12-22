package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertSame;

import org.bukkit.block.banner.PatternType;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Легаси-имена шаблонов знамён из старых blueprints (BentoBox и др.). */
final class LegacyPatternTypeTest {
    @BeforeAll
    static void registries() {
        RegistriesTest.vanillaSourceIfPresent();
    }

    @Test
    void legacyBannerPatternNamesResolveToModernTypes() {
        assertEquals("minecraft:small_stripes",
                PatternType.valueOf("STRIPE_SMALL").getKey().toString());
        assertSame(PatternType.SMALL_STRIPES, PatternType.valueOf("STRIPE_SMALL"));
        assertEquals("minecraft:circle", PatternType.valueOf("CIRCLE_MIDDLE").getKey().toString());
        assertEquals("minecraft:rhombus", PatternType.valueOf("RHOMBUS_MIDDLE").getKey().toString());
        assertEquals("minecraft:half_horizontal_bottom",
                PatternType.valueOf("HALF_HORIZONTAL_MIRROR").getKey().toString());
    }
}
