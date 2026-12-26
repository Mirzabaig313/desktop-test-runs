import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';

/// The initials' size for an avatar of [side] dp (avatar.rs).
double initialsSize(double side) =>
    side < AvatarTokens.smallBelow ? AvatarTokens.smallInitials : AvatarTokens.initials;

/// An avatar (avatar.rs): a 40 dp disc on `Fill` with a 1 dp `Separator` line and two initials
/// in 600 weight in the muted colour; selected, a `PrimaryFill` disc with a white check. It is
/// an image to accessibility services only with a [label]. Material has no avatar widget worth
/// the name (`CircleAvatar` has no line and no check), so this one is composed.
class Avatar extends StatelessWidget {
  const Avatar(this.initials, {this.selected = false, this.label, super.key});

  final String initials;
  final bool selected;
  final String? label;

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    const side = ListTokens.avatarSize;
    final disc = Container(
      width: side,
      height: side,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: selected ? c.primaryFill : c.surfacePressed,
        border: Border.all(color: selected ? c.primaryFill : c.separator),
      ),
      child: selected
          ? LucideIcon(Lucide.check, size: AvatarTokens.check, color: c.onPrimary)
          : Text(
              initials,
              style: Theme.of(context).textTheme.labelLarge?.copyWith(
                fontSize: initialsSize(side),
                fontWeight: FontWeight.values[AvatarTokens.initialsWeight ~/ 100 - 1],
                color: c.onSurfaceMuted,
              ),
            ),
    );
    if (label == null) return disc;
    return Semantics(label: label, image: true, excludeSemantics: true, child: disc);
  }
}
