type Macro = string | [body: string, args: number];

/** KaTeX's second names for commands MathJax has: "new=old". */
const ALIASES = `N=mathbb{N} Z=mathbb{Z} R=mathbb{R} natnums=mathbb{N} reals=mathbb{R} Reals=mathbb{R} cnums=mathbb{C} Complex=mathbb{C}
 Alpha=mathrm{A} Beta=mathrm{B} Chi=mathrm{X} Epsilon=mathrm{E} Eta=mathrm{H} Iota=mathrm{I} Kappa=mathrm{K} Mu=mathrm{M}
 Nu=mathrm{N} Omicron=mathrm{O} Rho=mathrm{P} Tau=mathrm{T} Zeta=mathrm{Z}
 alef=aleph alefsym=aleph bull=bullet clubs=clubsuit dag=dagger ddag=ddagger Dagger=ddagger diamonds=diamondsuit empty=emptyset exist=exists
 hearts=heartsuit image=Im infin=infty isin=in plusmn=pm real=Re sdot=cdot sect=S spades=spadesuit sub=subset sube=subseteq supe=supseteq
 thetasym=vartheta weierp=wp lang=langle rang=rangle
 larr=leftarrow lArr=Leftarrow Larr=Leftarrow rarr=rightarrow rArr=Rightarrow Rarr=Rightarrow uarr=uparrow uArr=Uparrow Uarr=Uparrow
 darr=downarrow dArr=Downarrow Darr=Downarrow harr=leftrightarrow hArr=Leftrightarrow Harr=Leftrightarrow
 lrarr=leftrightarrow lrArr=Leftrightarrow Lrarr=Leftrightarrow
 vcentcolon=mathrel{:} ratio=mathrel{:} coloncolon=dblcolon colonequals=coloneqq coloncolonequals=Coloneqq equalscolon=eqqcolon
 equalscoloncolon=Eqqcolon colonminus=coloneq coloncolonminus=Coloneq minuscolon=eqcolon minuscoloncolon=Eqcolon
 coloncolonapprox=Colonapprox coloncolonsim=Colonsim medspace=: thickspace=; enskip=enspace dotsx=ldots
 gdef=def xdef=def edef=def providecommand=newcommand operatornamewithlimits=operatorname* bold=mathbf bm=boldsymbol emph=textit textmd=text`;

/** Shorthands KaTeX, the desktop's renderer, knows and MathJax does not. */
export const mathMacros: Record<string, Macro> = {
  ...Object.fromEntries(ALIASES.split(/\s+/).map(alias => {
    const at = alias.indexOf("=");
    return [alias.slice(0, at), `\\${alias.slice(at + 1)}`];
  })),
  ...Object.fromEntries(["arctg", "arcctg", "ch", "cosec", "cotg", "ctg", "cth", "sh", "tg", "th"].map(name => [name, `\\operatorname{${name}}`])),
  argmax: "\\operatorname*{arg\\,max}", argmin: "\\operatorname*{arg\\,min}", plim: "\\operatorname*{plim}\\limits",
  llbracket: "\\mathopen{[\\mkern-3.2mu[}", rrbracket: "\\mathclose{]\\mkern-3.2mu]}",
  lBrace: "\\mathopen{\\{\\mkern-3.2mu[}", rBrace: "\\mathclose{]\\mkern-3.2mu\\}}",
  notag: "", nonumber: "", relax: "",
  notni: "\\not\\ni", pounds: "\\text{£}", copyright: "\\text{©}", P: "\\text{¶}",
  underbar: ["\\underline{\\text{#1}}", 1], raisebox: ["\\raise #1 {\\text{#2}}", 2], sout: ["\\enclose{horizontalstrike}{#1}", 1],
};
