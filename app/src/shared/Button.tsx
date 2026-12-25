import type { ButtonHTMLAttributes } from "react";

import styles from "./Button.module.css";

type Props = ButtonHTMLAttributes<HTMLButtonElement> & {
  look?: "usual" | "main" | "link" | "quietLink";
  isLarge?: boolean;
  /** Has the focus when its dialog opens. */
  "data-first"?: boolean;
};

const LOOKS = {
  usual: "",
  main: styles.main,
  link: styles.link,
  quietLink: `${styles.link} ${styles.quiet}`,
};

export function Button({
  look = "usual",
  isLarge = false,
  type = "button",
  className = "",
  ...rest
}: Props) {
  const size = isLarge ? styles.large : "";
  return (
    <button
      type={type}
      className={`${styles.button} ${LOOKS[look]} ${size} ${className}`}
      {...rest}
    />
  );
}
