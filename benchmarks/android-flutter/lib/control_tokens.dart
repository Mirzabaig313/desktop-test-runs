// The sizes of the redesign's controls at Soft's `Touch` density, in dp, copied from
// crates/framebind-widgets/src/control_styles.rs (the `TOUCH_*` styles) and from the constants of
// each widget's own file. test/control_tokens_test.dart reads those files and fails when a value
// here differs.

/// `TOUCH_SWITCH` and switch.rs: a 44 x 26 track with a 22 dp knob.
abstract final class SwitchTokens {
  static const double trackWidth = 44;
  static const double trackHeight = 26;
  static const double knobWidth = 22;
  static const double knobInset = 2;

  /// How much wider the knob grows while pressed.
  static const double pressWiden = 4;

  /// The knob's shadow: 1 dp down, sigma 1, zinc 950 at alpha 51.
  static const double knobShadowDy = 1;
  static const double knobShadowSigma = 1;
  static const int knobShadowAlpha = 51;

  /// A disabled switch's opacity, track and knob together.
  static const double disabledOpacity = 0.45;

  /// The slide's spring: stiffness and damping ratio of `SLIDE`.
  static const double slideStiffness = 900;
  static const double slideDampingRatio = 0.85;

  /// The weight of a switch row's title.
  static const int titleWeight = 500;
}

/// `TOUCH_LIST` and grouped_list.rs.
abstract final class ListTokens {
  static const double oneLineHeight = 56;
  static const double twoLineHeight = 68;
  static const double rowPadding = 16;
  static const double tileSize = 32;
  static const double avatarSize = 40;
  static const double separatorInset = 16;
  static const double sectionGap = 24;
  static const double leadingGap = 12;
  static const double tileRadius = 9;
  static const double tileLine = 1;
  static const double headerInset = 4;
  static const double headerGap = 8;
  static const double trailingIcon = 16;
  static const double tileIcon = 18;
  static const double disabledLeadingOpacity = 0.5;
  static const int titleWeight = 500;
}

/// `TOUCH_CHIP` and chip.rs; the disabled opacity is button.rs's.
abstract final class ChipTokens {
  static const double height = 32;
  static const double padding = 12;
  static const double gap = 8;
  static const double labelSize = 14;
  static const double icon = 16;
  static const double iconGap = 6;
  static const double disabledOpacity = 0.38;
}

/// `TOUCH_TOP_BAR`: the large title's row.
abstract final class TopBarTokens {
  static const double largeHeight = 64;
  static const double titleInset = 20;

  /// The icon in a bar's icon button, in dp.
  static const double icon = 20;
}

/// The search field: a text field's height and radius, field/slots.rs's icons.
abstract final class SearchTokens {
  /// `Controls::control_height` at `Touch`.
  static const double height = 44;

  /// `RADIUS.m`: the text field's corners.
  static const double radius = 12;
  static const double icon = 18;
  static const double disabledOpacity = 0.38;
}

/// avatar.rs.
abstract final class AvatarTokens {
  static const double initials = 14;
  static const double smallInitials = 11;

  /// An avatar under this side sets the smaller initials.
  static const double smallBelow = 32;
  static const int initialsWeight = 600;
  static const double check = 16;
}

/// `TOUCH_TAB_BAR` (an attached bar), the style's label defaults and the look's separator width.
abstract final class TabBarTokens {
  static const double height = 80;
  static const double pillWidth = 56;
  static const double pillHeight = 30;
  static const double icon = 22;
  static const double labelSize = 12;
  static const int labelWeight = 500;

  /// The colour role of the chosen tab's pill (`TabBarStyle::pill_role`).
  static const String pillRole = 'AccentTint';

  /// The line on top of the bar: `Controls::separator_width`.
  static const double line = 1;
}
