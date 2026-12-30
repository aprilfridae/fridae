/* Small technical illustrations for the official catalog. */
export function PluginArt({ id }: { id: string }) {
  const pt = (x: number, y: number, z: number) => [135 + (x - y) * .88, 68 + (x + y) * .435 - z].join(",");
  const cube = (x: number, y: number, z: number, w: number, h: number, d: number) => {
    const a=pt(x,y,z), b=pt(x+w,y,z), c=pt(x+w,y+h,z), e=pt(x,y+h,z);
    const f=pt(x+w,y,z-d), g=pt(x+w,y+h,z-d), k=pt(x,y+h,z-d);
    return <g>
      <path d={'M'+b+'L'+c+' '+g+' '+f+'Z'} fill="var(--pl-side)" />
      <path d={'M'+c+'L'+e+' '+k+' '+g+'Z'} fill="var(--pl-front)" />
      <path d={'M'+a+'L'+b+' '+c+' '+e+'Z'} fill="var(--pl-top)" />
    </g>;
  };
  return <svg class="pl-art" viewBox="0 0 270 138" aria-hidden="true" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-linecap="round">
    <g stroke-width=".55" opacity=".22">
      {[-3,-2,-1,0,1,2,3].map(i=><g>
        <path d={'M'+pt(-160,i*31,0)+'L'+pt(160,i*31,0)} />
        <path d={'M'+pt(i*31,-160,0)+'L'+pt(i*31,160,0)} />
      </g>)}
    </g>
    <g stroke-width=".85" opacity=".8">
      {[[26,37],[244,101],[53,108],[217,30]].map(([x,y])=><path transform={'translate('+x+' '+y+')'} d="M0-2.5v5M-2.5 0h5" />)}
    </g>
    <g stroke-width="1.05">
      {!["roblox","shorts"].includes(id) && cube(0,0,0,34,34,34)}
      {id==="roblox" && <>
        <path stroke-dasharray="2 3" opacity=".62" d="M135 9v120M81 40v55m108-55v55"/>
        {[0,1].map(layer=>[[0,0],[1,0],[0,1],[1,1]].map(([x,y])=>
          <g transform={layer&&!x&&!y?'translate(0 -6)':''}>{cube(x*31-29,y*31-29,layer?30:-2,27,27,25)}</g>
        ))}

        <path d="m135 13 6 3-6 3-6-3z" fill="currentColor"/>
      </>}
      {id==="shorts" && <>
        <g opacity=".7" stroke-width="1.25">
          {Array.from({length:45},(_,i)=>{const h=2+Math.abs(Math.sin(i*8.8)*Math.cos(i*.28))*24;return <path d={'M'+(25+i*5)+' '+(69-h/2)+'v'+h}/>;})}
        </g>
        {[-1,0,1].map(i=><g transform={'translate('+(135+i*16)+' '+(68-i*5)+') skewY(-13)'}>
          <rect x="-29" y="-42" width="55" height="86" rx="7" fill="var(--pl-side)" />
          <rect x="-25" y="-42" width="55" height="86" rx="7" fill="var(--pl-front)" />
          <rect x="-20" y="-36" width="45" height="66" rx="4" fill="var(--pl-top)" stroke-width=".8"/>
          <path d="M-17 37h38M-4-14l17 10L-4 6Z" fill="currentColor"/>
          <circle cx="-5" cy="37" r="1.8" fill="currentColor" />
        </g>)}
      </>}
    </g>
  </svg>;
}
