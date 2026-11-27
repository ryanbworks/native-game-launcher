#pragma once

#include <windows.h>

namespace LauncherConstants
{
    inline constexpr wchar_t WindowClassName[] = L"EternalLauncherMainWindow";
    inline constexpr wchar_t WindowTitle[] = L"Eternal Launcher";
    // Logical canvas. The whole interface scales uniformly from this size.
    inline constexpr int WindowWidth = 1280;
    inline constexpr int WindowHeight = 800;
    inline constexpr int MinimumWindowWidth = 1024;
    inline constexpr int MinimumWindowHeight = 640;
    inline constexpr float TitleBarHeight = 44.0F;
    inline constexpr float SidebarWidth = 76.0F;

    inline constexpr int NicknameInputId = 1001;
    inline constexpr int PlayButtonId = 1002;
    inline constexpr int OfflineButtonId = 1003;
    inline constexpr int OriginalButtonId = 1004;
    inline constexpr int UpdateDownloadButtonId = 1006;
    inline constexpr int CancelInstallationButtonId = 1007;
    inline constexpr int InstallationLogButtonId = 1008;

    // Window chrome.
    inline constexpr int MinimizeButtonId = 1101;
    inline constexpr int MaximizeButtonId = 1102;
    inline constexpr int CloseButtonId = 1103;
    // Sidebar navigation.
    inline constexpr int NavHomeId = 1111;
    inline constexpr int NavNewsId = 1112;
    inline constexpr int NavModsId = 1113;
    inline constexpr int NavSettingsId = 1114;
    inline constexpr int NavHelpId = 1115;
    inline constexpr int NavVersionsId = 1116;
    inline constexpr int NavScreenshotsId = 1117;
    inline constexpr int NavSkinsId = 1118;
    inline constexpr int NavigationCount = 8;
    // Home.
    inline constexpr int PlayMenuButtonId = 1121;
    inline constexpr int EditNicknameButtonId = 1122;
    inline constexpr int QuickFolderButtonId = 1123;
    inline constexpr int QuickRepairButtonId = 1124;
    inline constexpr int QuickLogsButtonId = 1125;
    inline constexpr int NewsCardFirstId = 1126;
    inline constexpr int NewsCardCount = 2;
    inline constexpr int NewsAllButtonId = 1129;
    inline constexpr int SpotlightReadButtonId = 1130;
    inline constexpr int SpotlightDismissButtonId = 1135;
    inline constexpr int CelebrationButtonId = 1136;
    inline constexpr int ModpackChangesOkButtonId = 1137;
    inline constexpr int ModpackChangesModsButtonId = 1138;
    inline constexpr int LevelsButtonId = 1139;       // the Tempo jogado stat
    inline constexpr int LevelsCloseButtonId = 1140;
    // Installation screen, once it ended without playing.
    inline constexpr int InstallationCloseButtonId = 1145;
    inline constexpr int InstallationRetryButtonId = 1146;
    // Achievements: the notice on Home and the two tabs of the levels screen.
    inline constexpr int AchievementToastButtonId = 1147;
    inline constexpr int LevelsTabLevelsId = 1148;
    inline constexpr int LevelsTabAchievementsId = 1149;
    // Conta Eternal sign-in.
    inline constexpr int LoginUserInputId = 1301;
    inline constexpr int LoginPasswordInputId = 1302;
    inline constexpr int LoginSubmitButtonId = 1303;
    inline constexpr int LoginRegisterButtonId = 1304;
    inline constexpr int LoginCloseButtonId = 1305;
    inline constexpr int AccountSignOutButtonId = 1306;
    inline constexpr int LoginConfirmInputId = 1307;
    // Skins page.
    inline constexpr int SkinCardFirstId = 1311;
    inline constexpr int SkinCardCount = 12;
    inline constexpr int SkinUseButtonId = 1323;
    inline constexpr int SkinResetButtonId = 1324;
    inline constexpr int SkinAddButtonId = 1325;
    inline constexpr int SkinFolderButtonId = 1326;
    inline constexpr int SkinClassicButtonId = 1327;
    inline constexpr int SkinSlimButtonId = 1328;
    inline constexpr int SkinRemoveButtonId = 1329;
    inline constexpr int SkinSignInButtonId = 1330;
    // Skins page, Explorar tab: the group's and the community's skins.
    inline constexpr int SkinMineTabId = 1331;
    inline constexpr int SkinExploreTabId = 1332;
    inline constexpr int SkinShareButtonId = 1333;
    inline constexpr int SkinSaveButtonId = 1334;
    inline constexpr int SkinReportButtonId = 1335;
    inline constexpr int SkinRefreshButtonId = 1336;
    inline constexpr int SkinSearchInputId = 1337;
    inline constexpr int SkinSearchButtonId = 1338;
    inline constexpr int SkinFilterFirstId = 1339;  // Todas, Do grupo, Compartilhadas, Populares
    inline constexpr int SkinFilterCount = 4;
    inline constexpr int SkinTurnFrontId = 1343;
    inline constexpr int SkinTurnBackId = 1344;
    // Leve, Equilibrado and Máximo on the player card.
    inline constexpr int PerformanceFirstId = 1345;
    inline constexpr int PerformanceCount = 3;
    inline constexpr int RetryServerButtonId = 1131;
    inline constexpr int VersionEternalButtonId = 1132;
    inline constexpr int VersionVanillaButtonId = 1133;
    inline constexpr int VersionChangeButtonId = 1134;
    // News page.
    inline constexpr int NewsLinkFirstId = 1141;
    inline constexpr int NewsLinkCount = 4;
    // Mods page.
    inline constexpr int ModsFolderButtonId = 1151;
    inline constexpr int ModsAddButtonId = 1152;
    inline constexpr int ModsRefreshButtonId = 1153;
    // Help page.
    inline constexpr int HelpRepairButtonId = 1161;
    inline constexpr int HelpInstallLogButtonId = 1162;
    inline constexpr int HelpForgeLogButtonId = 1163;
    inline constexpr int HelpGameLogButtonId = 1164;
    inline constexpr int HelpLogsFolderButtonId = 1165;
    inline constexpr int HelpCopySupportButtonId = 1166;
    inline constexpr int HelpReportIssueButtonId = 1167;
    inline constexpr int HelpDataFolderButtonId = 1168;
    // Screenshots page: a grid of cards and the full-size viewer.
    inline constexpr int ScreenshotCardFirstId = 1171;
    inline constexpr int ScreenshotCardCount = 12;
    inline constexpr int ScreenshotsFolderButtonId = 1183;
    inline constexpr int ScreenshotsRefreshButtonId = 1184;
    inline constexpr int ViewerBackButtonId = 1185;
    inline constexpr int ViewerPreviousButtonId = 1186;
    inline constexpr int ViewerNextButtonId = 1187;
    inline constexpr int ViewerCopyButtonId = 1188;
    inline constexpr int ViewerFolderButtonId = 1189;
    inline constexpr int ViewerOpenButtonId = 1190;
    inline constexpr int ViewerDeleteButtonId = 1191;
    inline constexpr int ScreenshotsMineTabId = 1192;
    inline constexpr int ScreenshotsGroupTabId = 1193;
    inline constexpr int ViewerShareButtonId = 1194;
    inline constexpr int ViewerReportButtonId = 1195;

    // Popup and tray menu commands.
    inline constexpr UINT MenuOpenGameFolder = 40001;
    inline constexpr UINT MenuOpenModsFolder = 40002;
    inline constexpr UINT MenuRepair = 40003;
    inline constexpr UINT MenuOpenLogs = 40004;
    inline constexpr UINT MenuTrayOpen = 40011;
    inline constexpr UINT MenuTrayExit = 40012;

    inline constexpr UINT_PTR GameProcessTimerId = 2001;
    inline constexpr UINT_PTR AnimationTimerId = 2002;
    inline constexpr UINT_PTR InstallationProgressTimerId = 2003;
    inline constexpr UINT_PTR PlaytimeTimerId = 2004;
    inline constexpr UINT_PTR ServerRetryTimerId = 2005;
    inline constexpr UINT_PTR LeaderboardTimerId = 2006;
    inline constexpr UINT_PTR SkinLookupTimerId = 2007;

    inline constexpr UINT FileServerResultMessage = WM_APP + 1;
    inline constexpr UINT JavaRuntimeProgressMessage = WM_APP + 2;
    inline constexpr UINT JavaRuntimeResultMessage = WM_APP + 3;
    inline constexpr UINT GameInstallationProgressMessage = WM_APP + 4;
    inline constexpr UINT GameInstallationResultMessage = WM_APP + 5;
    inline constexpr UINT MicrosoftDeviceCodeMessage = WM_APP + 6;
    inline constexpr UINT MicrosoftAuthResultMessage = WM_APP + 7;
    inline constexpr UINT InterfaceRedrawMessage = WM_APP + 8;
    inline constexpr UINT LauncherUpdateProgressMessage = WM_APP + 9;
    inline constexpr UINT LauncherUpdateResultMessage = WM_APP + 10;
    inline constexpr UINT InstallationProgressMessage = WM_APP + 11;
    inline constexpr UINT NewsResultMessage = WM_APP + 12;
    inline constexpr UINT TrayIconMessage = WM_APP + 13;
    inline constexpr UINT PlaytimeSyncMessage = WM_APP + 14;
    inline constexpr UINT LeaderboardResultMessage = WM_APP + 15;
    inline constexpr UINT SkinLookupResultMessage = WM_APP + 16;
    // lParam: ScreenshotImage*, or nullptr once the worker finished its list.
    inline constexpr UINT ScreenshotImageMessage = WM_APP + 17;
    // lParam: GalleryEvent* (list, picture, upload, removal or report result).
    inline constexpr UINT GalleryEventMessage = WM_APP + 18;
    // lParam: EternalAuthResult* (sign-in) / EternalReady* (checked session and agent before playing).
    inline constexpr UINT EternalAuthMessage = WM_APP + 19;
    inline constexpr UINT EternalReadyMessage = WM_APP + 20;
    // lParam: SkinEvent* (current skin fetched, upload or reset finished).
    inline constexpr UINT SkinEventMessage = WM_APP + 21;
    // lParam: EternalFirstAccess* (is this nickname a reserved account awaiting a password).
    inline constexpr UINT EternalFirstAccessMessage = WM_APP + 22;
    // lParam: AchievementsResult* (MainPage), the stats behind the achievements.
    inline constexpr UINT AchievementsMessage = WM_APP + 23;
    // Repaints the whole window, children included, once it is visible again.
    inline constexpr UINT WindowRepaintMessage = WM_APP + 24;
}
