//! 16x16 pictures, one character per pixel.

pub fn color(b: u8) -> Option<u32> {
    Some(match b {
        b'#' => 0x000000,
        b'w' => 0xffffff,
        b'g' => 0x808080,
        b'r' => 0xb8143c,
        b'p' => 0xec5a80,
        b'b' => 0x296931,
        b'l' => 0x8ccb52,
        b'c' => 0x00ffff,
        b'y' => 0xffd24a,
        b'd' => 0x808000,
        b'o' => 0xffffff,
        _ => return None,
    })
}

/// Application icon as `_NET_WM_ICON` data: 16x16 and 32x32.
pub fn app_icon() -> Vec<u32> {
    crate::ruztpi::net_wm_icon()
}

/// Toolbox pictures in the order of `Tool::ALL`.
pub const TOOLS: [[&str; 16]; 11] = [
    // Select
    [
        "", "", " ## ## ## ## #", " #            ", "              #", " #            #", " #             ",
        "              #", " #            #", " #             ", "              #", " #            #",
        " # ## ## ## ## ", "", "", "",
    ],
    // Eraser
    [
        "", "", "", "        #####", "       #ppppp##", "      #ppppp#p#", "     #ppppp#pp#", "    #ppppp#pp#",
        "   #######pp#", "   #wwwww#p#", "   #wwwww##", "   #######", "", "", "", "",
    ],
    // Fill
    [
        "", "      ##", "     #  #", "     # ##", "    ####w#", "   #wwwwww#", "  #wwwwwwww#rr",
        " #wwwwwwwwwwrrr", "  #wwwwwwww#rrr", "   #wwwwww# rrr", "    #wwww#   rr", "     #ww#    r",
        "      ##", "", "", "",
    ],
    // Picker
    [
        "", "           ###", "          #####", "          #####", "       #########", "        ######",
        "        #w###", "       #ww# ##", "      #ww#", "     #ww#", "    #rw#", "   #rr#", "   #r#",
        "  ##", "  #", "",
    ],
    // Zoom
    [
        "", "    #####", "   #ccwcc#", "  #cwccccc#", "  #cwccccc#", "  #cccccccc", "  #ccccccc#",
        "   #ccccc#", "    ######", "          ##", "           ##", "            ##", "             ##",
        "              #", "", "",
    ],
    // Pencil
    [
        "", "           ##", "          #pp#", "         #yrp#", "        #yyd#", "       #yyd#",
        "      #yyd#", "     #yyd#", "    #yyd#", "   #yyd#", "   #wd#", "   #ww#", "   ###", "  #", "", "",
    ],
    // Brush
    [
        "", "             ##", "            #dd#", "           #dd#", "          #dd#", "         #dd#",
        "        #dd#", "      ##gg#", "     #gggg", "    #rrrg#", "   #rrrrr#", "  #rrrrr#", "  #rrrr#",
        " #rr###", " ##", "",
    ],
    // Text
    [
        "", "", "       ##", "       ##", "      ####", "      # ##", "     #  ###", "     #   ##",
        "    #######", "    #     ##", "   #      ##", "  ####   ####", "", "", "", "",
    ],
    // Line
    [
        "", "", "  ##", "   ##", "    ##", "     ##", "      ##", "       ##", "        ##", "         ##",
        "          ##", "           ##", "            ##", "", "", "",
    ],
    // Rectangle
    [
        "", "", "", " ##############", " #            #", " #            #", " #            #",
        " #            #", " #            #", " #            #", " #            #", " ##############", "",
        "", "", "",
    ],
    // Ellipse
    [
        "", "", "", "     ######", "   ##      ##", "  #          #", " #            #", " #            #",
        " #            #", "  #          #", "   ##      ##", "     ######", "", "", "", "",
    ],
];

pub const CHECK: [&str; 6] = [
    "      #",
    "     ##",
    "#   ## ",
    "## ##  ",
    " ###   ",
    "  #    ",
];
/// Folder and picture file in the Open dialog.
pub const FOLDER: [&str; 11] = [
    "  ####          ",
    " #yyyy#         ",
    "#yyyyyy#######  ",
    "#yoyoyoyoyoyoy# ",
    "#oyoyoyoyoyoyo# ",
    "#yoyoyoyoyoyoy# ",
    "#oyoyoyoyoyoyo# ",
    "#yoyoyoyoyoyoy# ",
    "#oyoyoyoyoyoyo# ",
    "#yoyoyoyoyoyoy# ",
    "############### ",
];
pub const APP: [&str; 16] = [
    "                ",
    "################",
    "#wwwwwwwwwwwwww#",
    "#wccccccccccccw#",
    "#wccccccccyyccw#",
    "#wccccccccyyccw#",
    "#wccccgcccccccw#",
    "#wcccgggccccccw#",
    "#wccgggggccgccw#",
    "#wcgggggggggggw#",
    "#wggggggggggggw#",
    "#wggggggggggggw#",
    "#wwwwwwwwwwwwww#",
    "################",
    "                ",
    "                ",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_fit_their_grid() {
        assert!(TOOLS.iter().flatten().all(|row| row.len() <= 16));
        assert_eq!(app_icon().len(), 2 + 256 + 2 + 1024);
    }
}
