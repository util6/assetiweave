import type { FieldErrors, Resolver } from "react-hook-form";
import type { SourceImportFormValues } from "../../utils/sourceImport";

export type SourceFormValues = SourceImportFormValues;

export function validateSourceFormValues(
  values: SourceFormValues,
): FieldErrors<SourceFormValues> {
  const errors: FieldErrors<SourceFormValues> = {};
  if (values.rootPath.trim().length === 0) {
    errors.rootPath = { type: "validate", message: "required" };
  }
  const trimmedPriority = values.priority.trim();
  if (trimmedPriority !== "" && !Number.isInteger(Number(trimmedPriority))) {
    errors.priority = { type: "validate", message: "invalid" };
  }
  return errors;
}

export const sourceFormResolver: Resolver<SourceFormValues> = async (
  values,
) => {
  const errors = validateSourceFormValues(values);
  if (Object.keys(errors).length > 0) {
    return { values: {}, errors };
  }
  return { values, errors: {} };
};
