// A labelled text input: the label over the field.

import { Field, FieldLabel } from "@ui-sdk/react/field";
import { Input } from "@ui-sdk/react/input";
import type { ComponentProps } from "react";
import { input } from "./styles";

type Props = Omit<ComponentProps<typeof Input>, "className"> & { label: string };

export function TextField({ label, ...props }: Props) {
  return (
    <Field className="flex flex-col gap-1.5">
      <FieldLabel className="text-xs font-medium text-muted">{label}</FieldLabel>
      <Input className={input} {...props} />
    </Field>
  );
}
