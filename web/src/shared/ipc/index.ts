import type { CommandError } from "./bindings";

export { commands, events } from "./bindings";
export type {
  ActiveTransferDto,
  ActiveTransferLineDto,
  AppliedTrackDto,
  AutoScopeDto,
  BatchResultDto,
  BatchRowDto,
  CandidateDto,
  CatalogDto,
  CoverArtOutcomeDto,
  CommandError,
  ConnectionDto,
  EngineStatusDto,
  EntryDto,
  DecadeDto,
  DuplicateCopyDto,
  DuplicateDto,
  SharedFileDto,
  SharedTrackDto,
  EngineModeDto,
  FoldersDto,
  HealthDto,
  HealthRowDto,
  MaintenanceAppliedDto,
  MaintenanceApplyOptions,
  MaintenanceProgress,
  JobFailureDto,
  JobGroupDto,
  JobsView,
  LetterDto,
  LibraryPage,
  MaintenanceDto,
  MatchDto,
  PaletteHitDto,
  PickedTrackDto,
  PickDto,
  PlanDto,
  ListRequest,
  LookupDto,
  ArtworkVariantDto,
  AutoView,
  HandlingRow,
  ScanReleaseArtworkDto,
  PausedDto,
  ScheduleDto,
  NeedsYouView,
  Notice,
  PreferencesDto,
  QualityTierDto,
  ReportFileDto,
  ReleaseRow,
  ReleaseView,
  RunningDto,
  ScopeDto,
  StatisticsView,
  SettingsDto,
  SortDto,
  SourceCheckDto,
  SourceFileDto,
  StatusDto,
  StoppedDto,
  SuggestionDto,
  TimelineRowDto,
  TrackPickDto,
  TrackRow,
  TransferStateDto,
  UpdateCheckDto,
  WaitingFileDto,
} from "./bindings";
export { confirmAction } from "./confirm";
export { downloadTextFile, openInBrowser, pickFolder, pickSavePath } from "./native";
export { inShell } from "./transport";

/** Whether a download was refused for a file the matcher doubts: the one refusal the user can overrule. */
export const isUnverifiedRefusal = (error: unknown): boolean =>
  typeof error === "object" &&
  error !== null &&
  "code" in error &&
  error.code === ("unverified" satisfies CommandError["code"]);

/** What a failed command says, for showing next to the control that sent it. */
export const errorMessage = (error: unknown): string => {
  if (
    typeof error === "object" &&
    error !== null &&
    "message" in error &&
    typeof error.message === "string"
  ) {
    return error.message;
  }
  return String(error);
};
