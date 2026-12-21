package com.mojang.math;

/** NMS/DFU {@code OctahedralGroup}: группа поворотов куба (заглушка). */
public enum OctahedralGroup implements net.minecraft.util.StringRepresentable {
    IDENTITY("identity"),
    ROT_180_FACE_XY("rot_180_face_xy"),
    ROT_180_FACE_XZ("rot_180_face_xz"),
    ROT_180_FACE_YZ("rot_180_face_yz"),
    ROT_120_NNN("rot_120_nnn"),
    ROT_120_NNP("rot_120_nnp"),
    ROT_120_NPN("rot_120_npn"),
    ROT_120_NPP("rot_120_npp"),
    ROT_120_PNN("rot_120_pnn"),
    ROT_120_PNP("rot_120_pnp"),
    ROT_120_PPN("rot_120_ppn"),
    ROT_120_PPP("rot_120_ppp"),
    ROT_180_EDGE_XY_NEG("rot_180_edge_xy_neg"),
    ROT_180_EDGE_XY_POS("rot_180_edge_xy_pos"),
    ROT_180_EDGE_XZ_NEG("rot_180_edge_xz_neg"),
    ROT_180_EDGE_XZ_POS("rot_180_edge_xz_pos"),
    ROT_180_EDGE_YZ_NEG("rot_180_edge_yz_neg"),
    ROT_180_EDGE_YZ_POS("rot_180_edge_yz_pos"),
    ROT_90_X_NEG("rot_90_x_neg"),
    ROT_90_X_POS("rot_90_x_pos"),
    ROT_90_Y_NEG("rot_90_y_neg"),
    ROT_90_Y_POS("rot_90_y_pos"),
    ROT_90_Z_NEG("rot_90_z_neg"),
    ROT_90_Z_POS("rot_90_z_pos"),
    INVERSION("inversion"),
    INVERT_X("invert_x"),
    INVERT_Y("invert_y"),
    INVERT_Z("invert_z"),
    ROT_60_REF_NNN("rot_60_ref_nnn"),
    ROT_60_REF_NNP("rot_60_ref_nnp"),
    ROT_60_REF_NPN("rot_60_ref_npn"),
    ROT_60_REF_NPP("rot_60_ref_npp"),
    ROT_60_REF_PNN("rot_60_ref_pnn"),
    ROT_60_REF_PNP("rot_60_ref_pnp"),
    ROT_60_REF_PPN("rot_60_ref_ppn"),
    ROT_60_REF_PPP("rot_60_ref_ppp"),
    SWAP_XY("swap_xy"),
    SWAP_YZ("swap_yz"),
    SWAP_XZ("swap_xz"),
    SWAP_NEG_XY("swap_neg_xy"),
    SWAP_NEG_YZ("swap_neg_yz"),
    SWAP_NEG_XZ("swap_neg_xz"),
    ROT_90_REF_X_NEG("rot_90_ref_x_neg"),
    ROT_90_REF_X_POS("rot_90_ref_x_pos"),
    ROT_90_REF_Y_NEG("rot_90_ref_y_neg"),
    ROT_90_REF_Y_POS("rot_90_ref_y_pos"),
    ROT_90_REF_Z_NEG("rot_90_ref_z_neg"),
    ROT_90_REF_Z_POS("rot_90_ref_z_pos"),
    BLOCK_ROT_X_270("block_rot_x_270"),
    BLOCK_ROT_X_180("block_rot_x_180"),
    BLOCK_ROT_X_90("block_rot_x_90"),
    BLOCK_ROT_Y_270("block_rot_y_270"),
    BLOCK_ROT_Y_180("block_rot_y_180"),
    BLOCK_ROT_Y_90("block_rot_y_90"),
    BLOCK_ROT_Z_270("block_rot_z_270"),
    BLOCK_ROT_Z_180("block_rot_z_180"),
    BLOCK_ROT_Z_90("block_rot_z_90");

    private final String name;

    OctahedralGroup(String name) {
        this.name = name;
    }

    @Override
    public String getSerializedName() {
        return this.name;
    }

    public OctahedralGroup inverse() {
        return this;
    }

    public OctahedralGroup compose(OctahedralGroup other) {
        return other == null ? this : other;
    }
}
