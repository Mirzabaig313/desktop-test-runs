//! `Debug` of the widget builders: the type's name and nothing else. A builder holds the app's
//! closures and texts, and a text may be one that must not reach a log.

use std::fmt;

macro_rules! name_only {
    ($($builder:ident),+ $(,)?) => {
        $(impl fmt::Debug for crate::$builder {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($builder)).finish_non_exhaustive()
            }
        })+
    };
}

// `missing_debug_implementations` (the crate root) names a builder that is missing here.
name_only!(
    Avatar,
    Button,
    Checkbox,
    Chip,
    ChipRow,
    Dialog,
    EmptyState,
    Expander,
    Flex,
    Grid,
    Icon,
    IconButton,
    Illustration,
    ImageView,
    Labelled,
    ListRow,
    ListSection,
    Notice,
    ProgressBar,
    Radio,
    RadioGroup,
    Refresh,
    Scaffold,
    ScrollView,
    SearchField,
    Segment,
    Segmented,
    Sidebar,
    SidebarRow,
    Slider,
    Snackbar,
    SnackbarHost,
    Spinner,
    SwipeRow,
    Switch,
    SwitchRow,
    TabBar,
    TabItem,
    Text,
    TextField,
    TopBar,
    WindowBar,
    VirtualGrid,
    VirtualList,
    WidthLayout,
);
