import React from 'react';

interface StableNavLabelProps {
  isActive: boolean;
  children: React.ReactNode;
  glitchText?: React.ReactNode;
}

/** Reserves the bold label width so changing the active tab cannot resize the navbar. */
export function StableNavLabel({ isActive, children, glitchText }: StableNavLabelProps) {
  const isString = typeof children === 'string';
  const glitchStr = typeof glitchText === 'string' ? glitchText : null;

  // When glitchText is provided with matching character count, render each character in its
  // own slot anchored to the exact width of the original character. This completely eliminates
  // layout shift and character jumping while scrambling.
  const renderedContent = isString && glitchStr && glitchStr.length === children.length ? (
    <span className="inline-flex">
      {children.split('').map((origChar, i) => (
        <span key={i} className="relative inline-flex items-center justify-center">
          {/* Invisible original character locks the slot width */}
          <span aria-hidden="true" className="invisible select-none">
            {origChar}
          </span>
          {/* Display character placed absolutely inside the exact slot */}
          <span className="absolute inset-0 flex items-center justify-center overflow-hidden select-none">
            {glitchStr[i]}
          </span>
        </span>
      ))}
    </span>
  ) : (
    glitchText ?? children
  );

  return (
    <span className="grid whitespace-nowrap">
      <span className="sr-only">{children}</span>
      <span
        aria-hidden="true"
        className={`col-start-1 row-start-1 font-sans text-xs ${
          isActive
            ? 'text-white font-bold'
            : 'text-neutral-400 group-hover:text-white font-normal'
        } min-w-0 max-w-full overflow-hidden select-none`}
      >
        {renderedContent}
      </span>
      <span
        aria-hidden="true"
        className="invisible col-start-1 row-start-1 font-sans text-xs font-bold"
      >
        {children}
      </span>
    </span>
  );
}
