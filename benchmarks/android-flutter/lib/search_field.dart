import 'package:material_ui/material_ui.dart';

import 'control_tokens.dart';
import 'lucide.dart';
import 'lucide_icon.dart';
import 'theme.dart';

/// Soft's search field on Material's `TextField`: 44 dp tall (the decoration's `constraints`),
/// 12 dp corners on `Surface` with a 1 dp `FieldBorder` line (2 dp `Primary` while focused), a
/// magnifier before the text, and a clear button, a 44 dp square, at the end that is built only
/// while there is text. [label] names the field for accessibility services.
class SoftSearchField extends StatefulWidget {
  const SoftSearchField({
    required this.controller,
    required this.label,
    this.placeholder = 'Search',
    this.clearLabel = 'Clear search',
    this.enabled = true,
    this.onChanged,
    super.key,
  });

  final TextEditingController controller;
  final String label;
  final String placeholder;
  final String clearLabel;
  final bool enabled;
  final ValueChanged<String>? onChanged;

  @override
  State<SoftSearchField> createState() => _SoftSearchFieldState();
}

class _SoftSearchFieldState extends State<SoftSearchField> {
  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_textChanged);
  }

  @override
  void didUpdateWidget(SoftSearchField old) {
    super.didUpdateWidget(old);
    if (old.controller != widget.controller) {
      old.controller.removeListener(_textChanged);
      widget.controller.addListener(_textChanged);
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_textChanged);
    super.dispose();
  }

  void _textChanged() => setState(() {});

  @override
  Widget build(BuildContext context) {
    final c = AppColors.of(context);
    final body = Theme.of(context).textTheme.bodyLarge;
    OutlineInputBorder border(Color color, double width) => OutlineInputBorder(
      borderRadius: BorderRadius.circular(SearchTokens.radius),
      borderSide: BorderSide(color: color, width: width),
    );
    final field = TextField(
      controller: widget.controller,
      enabled: widget.enabled,
      onChanged: widget.onChanged,
      style: body?.copyWith(color: c.onSurface),
      cursorColor: c.primary,
      textAlignVertical: TextAlignVertical.center,
      textInputAction: TextInputAction.search,
      textCapitalization: TextCapitalization.none,
      decoration: InputDecoration(
        constraints: const BoxConstraints.tightFor(height: SearchTokens.height),
        isDense: true,
        filled: true,
        fillColor: c.surface,
        contentPadding: EdgeInsets.zero,
        hintText: widget.placeholder,
        hintStyle: body?.copyWith(color: c.onSurfaceFaint),
        prefixIcon: Padding(
          padding: const EdgeInsets.only(left: Space.m, right: Space.s),
          child: LucideIcon(Lucide.search, size: SearchTokens.icon, color: c.onSurfaceFaint),
        ),
        prefixIconConstraints: const BoxConstraints(),
        suffixIcon: widget.controller.text.isEmpty ? null : _clearButton(c),
        suffixIconConstraints: const BoxConstraints.tightFor(
          width: SearchTokens.height,
          height: SearchTokens.height,
        ),
        enabledBorder: border(c.fieldBorder, 1),
        disabledBorder: border(c.fieldBorder, 1),
        focusedBorder: border(c.primary, 2),
      ),
    );
    return Semantics(
      label: widget.label,
      child: Opacity(opacity: widget.enabled ? 1 : SearchTokens.disabledOpacity, child: field),
    );
  }

  Widget _clearButton(AppColors c) => IconButton(
    tooltip: widget.clearLabel,
    padding: EdgeInsets.zero,
    constraints: const BoxConstraints.tightFor(
      width: SearchTokens.height,
      height: SearchTokens.height,
    ),
    icon: LucideIcon(Lucide.x, size: SearchTokens.icon, color: c.onSurfaceFaint),
    onPressed: () {
      widget.controller.clear();
      widget.onChanged?.call('');
    },
  );
}
