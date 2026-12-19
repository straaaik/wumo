'use strict';
const byId = id => document.getElementById(id);
const items = Array.from(document.querySelectorAll('.item'));
const shot = byId('image'), scrollArea = byId('scroll'), grid = byId('grid');
const dialog = byId('dialog'), promptBox = byId('text');
const number = i => String(i + 1).padStart(2, '0');
const labels = items.map(item=>item.querySelector('span').textContent);
const label = i => labels[i];
const src = i => 'screens/' + items[i].dataset.id + '.png';
let current = 0, nativeSize = false, inGrid = false;
function move(name, title) {
  byId(name).setAttribute('aria-label',title);
  byId(name).title = title;
}
function setZoom(isNative) {
  nativeSize = isNative;
  shot.classList.toggle('native',nativeSize);
  byId('zoom').textContent = nativeSize ? 'По ширине' : 'Масштаб 1:1';
}
function display(index) {
  inGrid = index === null;
  if (!inGrid) current = (index + items.length) % items.length;
  const item = items[current];
  for (const other of items) {
    other.stopScramble();
    if (!inGrid && item === other) other.setAttribute('aria-current','page');
    else other.removeAttribute('aria-current');
  }
  grid.hidden = !inGrid;
  shot.hidden = inGrid;
  byId('overview').disabled = inGrid;
  for (const id of ['prev','next','zoom','png']) byId(id).hidden = inGrid;
  byId('counter').textContent = (inGrid ? 'Всего ' : number(current) + ' / ') + items.length;
  byId('gridButton').textContent = inGrid ? 'К снимку' : 'Все снимки';
  byId('heading').textContent = inGrid ? 'Эталоны' : label(current);
  byId('description').textContent = inGrid ? 'Выбери снимок, чтобы рассмотреть детали.' : item.dataset.desc;
  byId('resolution').textContent = '';
  scrollArea.scrollTo(0,0);
  if (inGrid) return;
  shot.alt = label(current) + '. ' + item.dataset.desc;
  byId('png').href = src(current);
  shot.src = src(current);
  if (shot.complete && shot.naturalWidth) dimensions();
  if (!byId('list').hidden) item.scrollIntoView({block:'nearest',inline:'nearest'});
  if (!matchMedia('(prefers-reduced-motion: reduce)').matches)
    shot.animate([{opacity:0,transform:'translateY(12px) scale(.997)'},{opacity:1,transform:'none'}],
      {duration:280,easing:'cubic-bezier(.22,1,.36,1)'});
}
function dimensions(){
  if(!inGrid) byId('resolution').textContent = shot.naturalWidth+' × '+shot.naturalHeight+' px';
}
shot.onload = dimensions;
shot.onerror = () => byId('description').textContent = 'Снимок недоступен. Проверь папку screens рядом с index.html.';
// Reserve each original glyph's width and never expose the animation to assistive technology.
function bindLabel(item,original){
  const face = item.querySelector('span');
  face.className = 'navlabel';
  face.setAttribute('aria-hidden','true');
  item.setAttribute('aria-label',original);
  const letters = Array.from(original);
  const glyphs = '0123456789!#%&*+-=_~?/<>;:ABCDEFXYZ';
  const line = document.createElement('span');
  const slots = letters.map(letter=>{
    const slot = document.createElement('span');
    const showing = document.createElement('span');
    slot.textContent = showing.textContent = letter;
    slot.append(showing);
    line.append(slot);
    return showing;
  });
  const reserved = document.createElement('b');
  reserved.textContent = original;
  face.replaceChildren(reserved,line);
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  let animation, frame;
  item.stopScramble = () => {
    cancelAnimationFrame(frame);
    animation?.cancel();
    slots.forEach((slot,i)=>slot.textContent=letters[i]);
  };
  item.addEventListener('pointerleave',item.stopScramble);
  reduced.addEventListener('change',item.stopScramble);
  item.addEventListener('pointerenter',event=>{
    if(event.pointerType==='touch'||reduced.matches||item.hasAttribute('aria-current'))return;
    item.stopScramble();
    // Use the animation clock to evaluate the same eased progress as the brackets.
    animation = face.animate([{},{}],{duration:2000,easing:'cubic-bezier(.16,1,.3,1)',fill:'forwards'});
    let last = -Infinity;
    function tick(now){
      const progress = animation.effect.getComputedTiming().progress ?? 0;
      if(progress>=1 || animation.playState==='finished'){item.stopScramble();return;}
      if(now-last>=60){
        const k = Math.floor(Math.max(0,(progress-.12)/.88)*(letters.length+1));
        slots.forEach((slot,i)=>slot.textContent=(i<k||letters[i]===' ')? letters[i] : glyphs[Math.floor(Math.random()*glyphs.length)]);
        last=now;
      }
      frame=requestAnimationFrame(tick);
    }
    frame = requestAnimationFrame(tick);
  });
}
items.forEach((item,i) => {
  bindLabel(item,label(i));
  item.onclick = () => display(i);
  const thumb = document.createElement('button');
  thumb.className = 'thumb';
  const picture = document.createElement('img');
  picture.alt = '';
  picture.src = src(i);
  const small = document.createElement('small');
  small.textContent = number(i);
  thumb.append(picture,small,label(i));
  thumb.onclick = () => {display(i);scrollArea.focus({preventScroll:true});};
  grid.append(thumb);
});
byId('prev').onclick = () => display(current-1);
byId('next').onclick = () => display(current+1);
byId('gridButton').onclick = () => display(inGrid ? current : null);
byId('overview').onclick = () => { display(null); grid.children[current].focus(); };
byId('fold').onclick = () => {
  const hidden = byId('workspace').classList.toggle('folded');
  byId('list').hidden = hidden;
  move('fold',hidden ? 'Показать список' : 'Свернуть список');
};
byId('expand').onclick = () => {
  const wide = document.body.classList.toggle('wide');
  move('expand',wide ? 'Восстановить размер' : 'Развернуть');
};
byId('zoom').onclick = () => {setZoom(!nativeSize);scrollArea.scrollTo(0,0);};
shot.onclick = event => {
  const rect = shot.getBoundingClientRect();
  const x = (event.clientX - rect.x)/rect.width, y = (event.clientY - rect.y)/rect.height;
  setZoom(!nativeSize);
  scrollArea.scrollTo(x*shot.width-scrollArea.clientWidth/2, y*shot.height-scrollArea.clientHeight/2);
};
document.addEventListener('keydown',e => {
  if(dialog.open || e.ctrlKey || e.altKey || e.metaKey || inGrid) return;
  if(e.key==='ArrowRight' || e.key==='ArrowLeft') {
    e.preventDefault();
    display(current + (e.key==='ArrowRight'?1:-1));
    if(e.target.closest('nav')) items[current].focus({preventScroll:true});
  }
  if(e.key==='Escape') byId('overview').click();
});
promptBox.value = labsPrompt;
function openDialog(isPrompt){
  byId('modalHeading').textContent = isPrompt ? 'Мастер-промт' : 'Палитра 3D Labs';
  byId('info').textContent = isPrompt ? '3D LABS // 1.0' : 'sRGB · HEX';
  byId('swatches').hidden = isPrompt;
  promptBox.hidden = !isPrompt;
  byId('copyInside').hidden = !isPrompt;
  byId('tip').textContent = isPrompt ? 'Добавь к промту задачу, платформу и нужные экраны.' : 'Нажми на цвет, чтобы скопировать его код.';
  if(!dialog.open) dialog.showModal();
  byId('content').scrollTop = 0;
}
byId('prompt').onclick = () => openDialog(true);
byId('colors').onclick = () => openDialog(false);
dialog.querySelector('.close').onclick = () => dialog.close();
dialog.onclick = e => {
  const r = dialog.getBoundingClientRect();
  if(e.target===dialog && (e.clientX<r.x || e.clientX>r.right || e.clientY<r.y || e.clientY>r.bottom))dialog.close();
};
async function copy(value,isPrompt) {
  try {
    await navigator.clipboard.writeText(value);
  } catch {
    // Some browsers restrict Clipboard API on file URLs.
    if(isPrompt){openDialog(true);promptBox.focus();promptBox.select();}
    else {
      byId('tip').textContent = value;
      const selection = window.getSelection();
      selection.selectAllChildren(byId('tip'));
    }
    let copied = false;
    try{copied = document.execCommand('copy');}catch{}
    if(!copied){
      if(isPrompt)byId('tip').textContent = 'Промт выделен. Используй Ctrl+C или ⌘C.';
      return;
    }
  }
  if(dialog.open) byId('tip').textContent = isPrompt ? 'Промт скопирован' : 'Скопировано '+value;
  else {
    const btn = byId('copy');
    btn.textContent = 'Промт скопирован';
    setTimeout(()=>{btn.textContent='Скопировать промт';},1800);
  }
}
byId('copy').onclick = byId('copyInside').onclick = () => copy(labsPrompt,true);
for (const [name,color] of Object.entries(labsColors)){
  const button = document.createElement('button');
  button.className = 'swatch';
  const sample = document.createElement('i');
  sample.style.backgroundColor = color;
  const hex = document.createElement('small');
  hex.textContent = color;
  button.append(sample,name,hex);
  button.onclick = () => copy(color,false);
  byId('swatches').append(button);
}
display(0);
