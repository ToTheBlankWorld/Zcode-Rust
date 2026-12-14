import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "../../lib/utils";

const buttonVariants = cva(
  "inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-[10px] text-[13px] font-medium transition-all duration-150 disabled:pointer-events-none disabled:opacity-45 [&_svg]:size-4 [&_svg]:shrink-0 cursor-pointer",
  {
    variants: {
      variant: {
        default: "bg-[var(--surface-hover)] text-[var(--text)] border border-[var(--border)] hover:brightness-125 shadow-[0_1px_2px_rgba(0,0,0,.25)]",
        primary: "bg-[var(--accent)] text-white border border-transparent hover:brightness-110 shadow-[0_2px_10px_rgba(247,76,0,.35)]",
        ghost: "bg-transparent text-[var(--dim)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)] border border-transparent",
        outline: "bg-transparent text-[var(--text)] border border-[var(--border)] hover:bg-[var(--surface-hover)]",
        danger: "bg-[#b62324] text-white border border-transparent hover:brightness-110",
      },
      size: {
        default: "h-9 px-3.5",
        sm: "h-7 px-2.5 text-xs",
        lg: "h-10 px-5 text-sm",
        icon: "h-8 w-8 p-0",
        iconXs: "h-6 w-6 p-0 [&_svg]:size-3.5",
      },
    },
    defaultVariants: { variant: "default", size: "default" },
  },
);

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement>, VariantProps<typeof buttonVariants> {}

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(({ className, variant, size, ...props }, ref) => (
  <button ref={ref} className={cn(buttonVariants({ variant, size }), className)} {...props} />
));
Button.displayName = "Button";

export { Button, buttonVariants };
