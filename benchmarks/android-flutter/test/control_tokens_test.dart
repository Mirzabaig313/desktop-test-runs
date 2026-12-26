import 'package:flutter_test/flutter_test.dart';
import 'package:fluttertwin/control_tokens.dart';

import 'support/framework_source.dart';

/// The sizes of the new controls (`control_tokens.dart`) against the files they are copied from:
/// `control_styles.rs` for the `TOUCH_*` styles, and the constants of each widget's own file.
void main() {
  final styles = readFramework('crates/framebind-widgets/src/control_styles.rs');
  final switchRs = readFramework('crates/framebind-widgets/src/switch.rs');
  final list = readFramework('crates/framebind-widgets/src/grouped_list.rs');
  final chip = readFramework('crates/framebind-widgets/src/chip.rs');
  final avatar = readFramework('crates/framebind-widgets/src/avatar.rs');
  final button = readFramework('crates/framebind-widgets/src/button.rs');
  final slots = readFramework('crates/framebind-widgets/src/field/slots.rs');
  final controls = readFramework('crates/framebind-widgets/src/controls.rs');
  final soft = readFramework('crates/framebind-widgets/src/soft.rs');

  test('switch sizes match TOUCH_SWITCH', () {
    expect(newArgs(statement(styles, 'TOUCH_SWITCH')), [
      SwitchTokens.trackWidth,
      SwitchTokens.trackHeight,
      SwitchTokens.knobWidth,
      SwitchTokens.knobInset,
      SwitchTokens.pressWiden,
    ]);
    final shadow = RegExp(
      r'ShadowStyle::new\(([\d.]+), ([\d.]+), Rgba\(9, 9, 11, (\d+)\)\)',
    ).firstMatch(statement(styles, 'KNOB_SHADOW'))!;
    expect(double.parse(shadow.group(1)!), SwitchTokens.knobShadowDy);
    expect(double.parse(shadow.group(2)!), SwitchTokens.knobShadowSigma);
    expect(int.parse(shadow.group(3)!), SwitchTokens.knobShadowAlpha);
  });

  test('switch motion and opacity match switch.rs', () {
    expect(f32(switchRs, 'DISABLED_OPACITY'), SwitchTokens.disabledOpacity);
    final slide = RegExp(
      r'const SLIDE: SpringConfig = SpringConfig::new\(([\d.]+), ([\d.]+)\)',
    ).firstMatch(switchRs)!;
    expect(double.parse(slide.group(1)!), SwitchTokens.slideStiffness);
    expect(double.parse(slide.group(2)!), SwitchTokens.slideDampingRatio);
    expect(u16(switchRs, 'TITLE_WEIGHT'), SwitchTokens.titleWeight);
  });

  test('list sizes match TOUCH_LIST', () {
    final touch = statement(styles, 'TOUCH_LIST');
    expect(newArgs(touch), [
      ListTokens.oneLineHeight,
      ListTokens.twoLineHeight,
      ListTokens.rowPadding,
      ListTokens.tileSize,
      ListTokens.avatarSize,
      ListTokens.separatorInset,
      ListTokens.sectionGap,
    ]);
    final gap = RegExp(r'with_leading_gap\(([\d.]+)\)').firstMatch(touch)!;
    expect(double.parse(gap.group(1)!), ListTokens.leadingGap);
    final tile = RegExp(r'with_tile\(([\d.]+), Some\(\(([\d.]+), ColorRole::Separator').firstMatch(touch)!;
    expect(double.parse(tile.group(1)!), ListTokens.tileRadius);
    expect(double.parse(tile.group(2)!), ListTokens.tileLine);
  });

  test('list constants match grouped_list.rs', () {
    expect(f32(list, 'HEADER_INSET_DP'), ListTokens.headerInset);
    expect(f32(list, 'HEADER_GAP_DP'), ListTokens.headerGap);
    expect(f32(list, 'TRAILING_ICON_DP'), ListTokens.trailingIcon);
    expect(f32(list, 'TILE_ICON_DP'), ListTokens.tileIcon);
    expect(f32(list, 'DISABLED_LEADING_OPACITY'), ListTokens.disabledLeadingOpacity);
    expect(u16(list, 'MEDIUM_WEIGHT'), ListTokens.titleWeight);
  });

  test('chip sizes match TOUCH_CHIP', () {
    expect(newArgs(statement(styles, 'TOUCH_CHIP')), [
      ChipTokens.height,
      ChipTokens.padding,
      ChipTokens.gap,
      ChipTokens.labelSize,
    ]);
    expect(f32(chip, 'ICON_DP'), ChipTokens.icon);
    expect(f32(chip, 'ICON_GAP_DP'), ChipTokens.iconGap);
    expect(f32(button, 'DISABLED_OPACITY'), ChipTokens.disabledOpacity);
  });

  test('top bar matches TOUCH_TOP_BAR', () {
    final args = newArgs(statement(styles, 'TOUCH_TOP_BAR'));
    expect(args[1], TopBarTokens.largeHeight);
    expect(args[3], TopBarTokens.titleInset);
  });

  test('search field matches the touch controls', () {
    expect(double.parse(touchControls(controls)[1]), SearchTokens.height);
    expect(f32(slots, 'ICON_DP'), SearchTokens.icon);
    final radius = RegExp(r'RADIUS_TOUCH: Radius = Radius::new\(([^)]*)\)').firstMatch(soft)!;
    expect(double.parse(radius.group(1)!.split(',')[1].trim()), SearchTokens.radius);
    expect(f32(button, 'DISABLED_OPACITY'), SearchTokens.disabledOpacity);
  });

  test('avatar matches avatar.rs', () {
    expect(f32(avatar, 'INITIALS_DP'), AvatarTokens.initials);
    expect(f32(avatar, 'SMALL_INITIALS_DP'), AvatarTokens.smallInitials);
    expect(f32(avatar, 'SMALL_BELOW_DP'), AvatarTokens.smallBelow);
    expect(f32(avatar, 'CHECK_DP'), AvatarTokens.check);
    expect(u16(avatar, 'INITIALS_WEIGHT'), AvatarTokens.initialsWeight);
  });

  test('tab bar matches TOUCH_TAB_BAR', () {
    // `TabBarStyle::new(height, item_width, pill_width, pill_height, icon_size, bottom_inset,
    // side_inset)`: an attached bar has no inset and Soft draws the label under the pill.
    final args = newArgs(statement(styles, 'TOUCH_TAB_BAR'));
    expect(args[0], TabBarTokens.height);
    expect(args[2], TabBarTokens.pillWidth);
    expect(args[3], TabBarTokens.pillHeight);
    expect(args[4], TabBarTokens.icon);
    expect([args[5], args[6]], [0, 0]);
  });

  test('tab bar label and line match defaults', () {
    expect(field(styles, 'label_size'), TabBarTokens.labelSize);
    expect(field(styles, 'label_weight').round(), TabBarTokens.labelWeight);
    expect(styles, contains('pill_role: ColorRole::${TabBarTokens.pillRole},'));
    expect(styles, contains('label_in_pill: false,'));
    // The top line is `Controls::separator_width`, the fifth argument of `TOUCH_CONTROLS`.
    expect(double.parse(touchControls(controls)[4]), TabBarTokens.line);
  });
}
